import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Gamepad2, Monitor, Power } from "lucide-react";

type Preferences = { closeToTray: boolean; game: "keep" | "minimize" | "tray" };
type Desktop = Preferences & { tray: boolean; startup: boolean | null };

export function SettingsPage() {
  const [data, setData] = useState<Desktop>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);

  useEffect(() => {
    if (isTauri()) void invoke<Desktop>("desktop_settings").then(setData, () => setError(true));
  }, []);

  async function save(change: Preferences | boolean) {
    setBusy(true);
    setError(false);
    try {
      setData(await invoke<Desktop>("save_settings", typeof change === "boolean"
        ? { startup: change } : { prefs: change }));
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }

  return <section className="preferences">
    <h1 tabIndex={-1}>Настройки лаунчера</h1>
    {!isTauri() ? <p>Настройки доступны в настольном приложении.</p> :
      !data && !error && <p>Читаем настройки…</p>}
    {data && <>
      <label>
        <Monitor /><span>Сворачивать в трей при закрытии
          <small>{data.tray ? "Для полного выхода выберите «Выйти» в меню значка Bumble Shield." : "Системный трей недоступен."}</small>
        </span>
        <input type="checkbox" role="switch" checked={data.closeToTray} disabled={busy || !data.tray}
          onChange={e => void save({ game: data.game, closeToTray: e.target.checked })} />
      </label>
      <label>
        <Gamepad2 /><span>При запуске Minecraft
          <small>Действие после передачи команды в Prism Launcher.</small>
        </span>
        <select value={data.game} disabled={busy} onChange={e => void save({
          closeToTray: data.closeToTray, game: e.target.value as Preferences["game"],
        })}>
          <option value="keep">Оставить открытым</option>
          <option value="minimize">Свернуть окно</option>
          {data.tray && <option value="tray">Убрать в трей</option>}
        </select>
      </label>
      {data.startup !== null && <label>
        <Power /><span>Запускать вместе с Windows
          <small>При входе в систему откроется лаунчер из текущей папки.</small>
        </span>
        <input type="checkbox" role="switch" checked={data.startup} disabled={busy}
          onChange={e => void save(e.target.checked)} />
      </label>}
    </>}
    <p role="status">{error ? "Не удалось прочитать или сохранить настройки." :
      data && (busy ? "Сохраняем…" : "Изменения сохраняются автоматически.")}</p>
  </section>;
}
