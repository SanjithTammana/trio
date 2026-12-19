export type CardState<T> = { data: T | null; error: string | null; loading: boolean };

export const initCard = <T,>(): CardState<T> => ({ data: null, error: null, loading: true });

export async function runCard<T>(
  fetcher: (signal: AbortSignal) => Promise<T>,
  setState: React.Dispatch<React.SetStateAction<CardState<T>>>,
  signal: AbortSignal,
) {
  try {
    const data = await fetcher(signal);
    if (!signal.aborted) setState({ data, error: null, loading: false });
  } catch (err) {
    if (!signal.aborted) {
      setState((prev) => ({
        data: prev.data,
        error: err instanceof Error ? err.message : String(err),
        loading: false,
      }));
    }
  }
}

export const fmtPct = (v: number) => `${(v * 100).toFixed(1)}%`;

export const fmtBytes = (b: number) =>
  b >= 1024 ** 3 ? `${(b / 1024 ** 3).toFixed(2)} GiB` : `${(b / 1024 ** 2).toFixed(1)} MiB`;
