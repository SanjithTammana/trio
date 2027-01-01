//! Lines of another program. One that never ends its line must not fill the memory.

use std::io::BufRead;

/// The longest line that is kept. Pictures come as text in a line, so it is large.
pub(crate) const LONGEST: usize = 64 << 20;

/// Every line of `from` without its end. One longer than `most` is left out, and the next one counts again.
pub(crate) fn each(from: impl BufRead) -> impl Iterator<Item = String> {
    upto(from, LONGEST)
}

fn upto(mut from: impl BufRead, most: usize) -> impl Iterator<Item = String> {
    std::iter::from_fn(move || {
        let (mut line, mut over) = (Vec::new(), false);
        loop {
            let piece = match from.fill_buf() {
                Ok(p) => p,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            };
            if piece.is_empty() {
                return (!line.is_empty() && !over).then(|| text(line));
            }
            let end = piece.iter().position(|b| *b == b'\n');
            let part = &piece[..end.unwrap_or(piece.len())];
            over |= line.len() + part.len() > most;
            if over {
                line = Vec::new();
            } else {
                line.extend_from_slice(part);
            }
            let used = end.map_or(piece.len(), |i| i + 1);
            from.consume(used);
            if end.is_some() {
                if !over {
                    return Some(text(line));
                }
                over = false;
            }
        }
    })
}

fn text(mut line: Vec<u8>) -> String {
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    String::from_utf8_lossy(&line).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn all(t: &[u8], piece: usize, most: usize) -> Vec<String> {
        upto(BufReader::with_capacity(piece, t), most).collect()
    }

    #[test]
    fn the_same_lines_however_they_arrive() {
        for piece in 1..12 {
            assert_eq!(all(b"one\r\n\ntwo\xff\nlast", piece, 99), ["one", "", "two\u{fffd}", "last"]);
        }
    }

    #[test]
    fn a_read_that_was_interrupted_is_made_again() {
        struct Shaky(u8);
        impl std::io::Read for Shaky {
            fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 => Err(std::io::ErrorKind::Interrupted.into()),
                    2 => std::io::Read::read(&mut &b"one\ntwo"[..], to),
                    _ => Err(std::io::ErrorKind::ConnectionReset.into()),
                }
            }
        }
        assert_eq!(each(BufReader::new(Shaky(0))).collect::<Vec<_>>(), ["one"]);
    }

    #[test]
    fn a_line_without_end_is_left_out_and_the_next_one_counts() {
        for piece in 1..12 {
            assert_eq!(all(b"12345\n123456\nok\n1234567", piece, 5), ["12345", "ok"]);
        }
        // Endless, as far as this test goes: nothing of it is kept.
        let endless = BufReader::new(std::io::Read::take(std::io::repeat(b'x'), 3 << 20));
        assert_eq!(upto(endless, 1000).count(), 0);
    }
}
