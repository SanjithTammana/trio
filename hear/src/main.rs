//! Turns speech into text on this computer. `trio-hear <model>` reads the sound from its input (16 bit, one channel, 16,000 a second)
//! and writes the text to its output. A program of its own, so that it gives its memory back and cannot stop anything else.

use std::io::Read;
use std::process::ExitCode;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// A second of sound, in samples.
const SECOND: usize = 16_000;
/// Longer than the window records. More than this is a mistake, not speech.
const MOST: u64 = 330 * 2 * SECOND as u64;

fn main() -> ExitCode {
    let said = match std::env::args().nth(1).as_deref() {
        None | Some("--help") => Err("say which model to use: trio-hear <model> < sound".into()),
        Some("--version") => Ok(env!("CARGO_PKG_VERSION").to_string()),
        Some(model) => read().and_then(|sound| hear(model, sound)),
    };
    match said {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn read() -> Result<Vec<f32>, String> {
    let mut raw = Vec::new();
    std::io::stdin().take(MOST + 1).read_to_end(&mut raw).map_err(|e| format!("could not read the sound: {e}"))?;
    if raw.len() as u64 > MOST {
        return Err("the sound is too long".into());
    }
    Ok(samples(&raw))
}

/// The sound as numbers from -1 to 1, with silence behind it: less than a second alone is refused by the model.
fn samples(raw: &[u8]) -> Vec<f32> {
    let mut all: Vec<f32> = raw.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
    if !all.is_empty() {
        all.resize(all.len() + SECOND / 2, 0.0);
        all.resize(all.len().max(SECOND * 3 / 2), 0.0);
    }
    all
}

fn hear(model: &str, sound: Vec<f32>) -> Result<String, String> {
    if sound.is_empty() {
        return Ok(String::new());
    }
    whisper_rs::install_logging_hooks();
    let failed = |e| format!("could not hear it: {e}");
    let whisper = WhisperContext::new_with_params(model, WhisperContextParameters::default()).map_err(failed)?;
    let mut state = whisper.create_state().map_err(failed)?;
    let mut how = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    how.set_n_threads(threads());
    how.set_print_progress(false);
    how.set_print_realtime(false);
    how.set_print_timestamps(false);
    how.set_suppress_nst(true);
    state.full(how, &sound).map_err(failed)?;
    let parts: Vec<String> =
        state.as_iter().filter(|s| s.no_speech_probability() < 0.6).filter_map(|s| s.to_str_lossy().ok().map(|t| t.into_owned())).collect();
    Ok(tidy(&parts))
}

/// Half of the computer stays free for the IDE and the agents.
fn threads() -> i32 {
    std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6)) as i32
}

/// One line of text. What the model says about a sound, such as `[BLANK_AUDIO]` or `(music)`, is not something you said.
fn tidy(parts: &[String]) -> String {
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !(p.starts_with('[') && p.ends_with(']') || p.starts_with('(') && p.ends_with(')')))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_about_sounds_are_not_words() {
        let parts = [" [BLANK_AUDIO]", " Run the tests ", "(music)", " (all of them) and\nthen stop."].map(String::from);
        assert_eq!(tidy(&parts), "Run the tests (all of them) and then stop.");
        assert_eq!(tidy(&[]), "");
    }

    #[test]
    fn short_sound_gets_silence_and_half_a_sample_is_dropped() {
        assert!(samples(&[]).is_empty());
        let s = samples(&[0, 128, 255, 127, 9]);
        assert_eq!(s.len(), SECOND * 3 / 2);
        assert_eq!(s[0], -1.0);
        assert!(s[1] > 0.99);
        assert_eq!(samples(&vec![0; 4 * SECOND]).len(), 2 * SECOND + SECOND / 2);
    }
}
