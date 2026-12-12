import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Bell, BellRing, CircleAlert, Download, PackageCheck, Settings, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";

const icons = { release: BellRing, download: Download, install: PackageCheck, error: CircleAlert };
type Notice = { id: number; kind: keyof typeof icons; title: string; body: string; time: number };
type Inbox = { items: Notice[]; read: number; sequence: number };

export function Notifications({ onPacks, onSettings }: { onPacks: () => void; onSettings: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [data, setData] = useState<Inbox>({ items: [], read: 0, sequence: 0 });
  const [error, setError] = useState(false);
  const request = useRef(0);

  const update = useCallback(async (action: { read?: number; clear?: number } = {}) => {
    const id = ++request.current;
    try {
      const result = await invoke<Inbox>("notifications", action);
      if (id === request.current) {
        setData(result);
        setError(false);
      }
    } catch {
      if (id === request.current) setError(true);
    }
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    const pending = listen("inbox-changed", () => void update());
    void pending.then(() => update(), () => update());
    return () => { void pending.then(stop => stop(), () => {}); };
  }, [update]);

  if (!isTauri()) return null;
  const count = data.items.filter(item => item.id > data.read).length;
  return <>
    <button className="button inbox-trigger" type="button" aria-haspopup="dialog"
      aria-label={count ? `Уведомления, непрочитанных ${count}` : "Уведомления"}
      onClick={() => { dialog.current?.showModal(); void update(); }}>
      <Bell size={17} />{count > 0 && <span aria-live="polite">{count}</span>}
    </button>
    <dialog ref={dialog} className="inbox" aria-labelledby="inbox-title">
      <header>
        <h2 id="inbox-title">Уведомления</h2>
        <button className="text-button" type="button" aria-label="Настроить уведомления"
          onClick={() => { dialog.current?.close(); onSettings(); }}><Settings size={19} /></button>
        <button className="text-button" type="button" aria-label="Закрыть"
          onClick={() => dialog.current?.close()}><X size={21} /></button>
      </header>
      {error && <p role="alert">Не удалось обновить историю уведомлений.</p>}
      {!data.items.length && !error && <p>Пока нет уведомлений</p>}
      {data.items.map(item => {
        const Icon = icons[item.kind];
        return <article key={item.id} className={item.id > data.read ? "unread" : ""}>
          <Icon size={20} />
          <div><h3>{item.title}</h3><p>{item.body}</p>
            <time>{new Date(item.time * 1000).toLocaleString("ru-RU", { dateStyle: "short", timeStyle: "short" })}</time>
          </div>
        </article>;
      })}
      {data.items.length > 0 && <footer>
        {count > 0 && <button className="text-button" type="button"
          onClick={() => void update({ read: data.sequence })}>Прочитать все</button>}
        <button className="text-button" type="button"
          onClick={() => void update({ clear: data.sequence })}>Очистить</button>
        <button className="button play" type="button"
          onClick={() => { dialog.current?.close(); onPacks(); }}>К сборкам</button>
      </footer>}
    </dialog>
  </>;
}
