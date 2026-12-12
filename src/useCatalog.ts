import { useCallback, useEffect, useRef, useState } from "react";
import { readCatalog, type CatalogView } from "./portal";

function describeError(error: unknown) {
  if (error === "invalid_response" || error instanceof SyntaxError) {
    return "Сайт вернул данные в неожиданном формате.";
  }
  if (typeof error === "object" && error !== null && "status" in error) {
    return `Сайт вернул ошибку HTTP ${String(error.status)}.`;
  }
  return "Нет связи с сайтом.";
}

type State = { view?: CatalogView; offline: boolean; message?: string };

export function useCatalog() {
  const [state, setState] = useState<State>({ offline: false });
  const [checking, setChecking] = useState(true);
  const refresh = useRef<() => void>(() => {});
  const reload = useCallback(() => refresh.current(), []);

  useEffect(() => {
    let active = true;
    let pending = false;
    let again = false;
    let timer: number | undefined;
    let nextCheck = 0;

    async function check() {
      if (pending) { again = true; return; }
      pending = true;
      window.clearTimeout(timer);
      setChecking(true);
      let offline = true;
      try {
        const view = await readCatalog();
        if (!active) return;
        offline = view.offline;
        setState({ view, offline, message: offline ? "Сайт недоступен." : undefined });
      } catch (error) {
        if (!active) return;
        // Keep the already displayed online view during a temporary interruption.
        setState(previous => ({
          view: previous.view && !previous.view.offline &&
            (error === "network" || error instanceof TypeError ||
              (typeof error === "object" && error !== null && "status" in error && Number(error.status) >= 500))
            ? previous.view : undefined,
          offline: true,
          message: describeError(error),
        }));
      } finally {
        pending = false;
        if (active) {
          if (again) {
            again = false;
            void check();
          } else {
            setChecking(false);
            const delay = offline ? 30_000 : 300_000;
            nextCheck = Date.now() + delay;
            timer = window.setTimeout(() => void check(), delay);
          }
        }
      }
    }

    const reconnect = () => void check();
    const visible = () => {
      if (!document.hidden && !pending && Date.now() >= nextCheck) void check();
    };
    refresh.current = reconnect;
    window.addEventListener("online", reconnect);
    window.addEventListener("offline", reconnect);
    document.addEventListener("visibilitychange", visible);
    void check();
    return () => {
      active = false;
      window.clearTimeout(timer);
      window.removeEventListener("online", reconnect);
      window.removeEventListener("offline", reconnect);
      document.removeEventListener("visibilitychange", visible);
    };
  }, []);

  return { ...state, catalog: state.view?.catalog, savedAt: state.view?.savedAt, checking, reload };
}
