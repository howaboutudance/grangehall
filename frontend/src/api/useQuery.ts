// SPDX-License-Identifier: AGPL-3.0-only

// Minimal fetch-on-mount hook; deliberately lean (no query library).
import { ConnectError } from "@connectrpc/connect";
import { useCallback, useEffect, useRef, useState } from "react";

export interface QueryState<T> {
  data?: T;
  error?: ConnectError;
  loading: boolean;
  reload: () => void;
}

export function useQuery<T>(
  fn: () => Promise<T>,
  deps: readonly unknown[],
): QueryState<T> {
  const [data, setData] = useState<T>();
  const [error, setError] = useState<ConnectError>();
  const [loading, setLoading] = useState(true);
  const [nonce, setNonce] = useState(0);
  const fnRef = useRef(fn);
  fnRef.current = fn;

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(undefined);
    fnRef
      .current()
      .then((d) => {
        if (!cancelled) {
          setData(d);
          setLoading(false);
        }
      })
      .catch((e: unknown) => {
        if (!cancelled) {
          setError(ConnectError.from(e));
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [...deps, nonce]);

  const reload = useCallback(() => setNonce((n) => n + 1), []);

  return { data, error, loading, reload };
}
