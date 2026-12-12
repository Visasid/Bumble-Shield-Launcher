import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { BellRing, CircleAlert, Download, Gamepad2, Monitor, PackageCheck, Power } from "lucide-react";

const categories = [
  ["release", "Новые версии сборок", "Проверять выпуски при обновлении каталога и каждые 15 минут.", BellRing],
  ["download", "Завершение загрузки", "Когда скачанные файлы прошли проверку.", Download],
  ["install", "Установка и откат", "Когда сборка готова к запуску в Prism Launcher.", PackageCheck],
  ["error", "Ошибки сборок", "Если проверка, установка или откат завершились ошибкой.", CircleAlert],
] as const;
type Preferences = { muted: string[]; closeToTray: boolean; game: "keep" | "minimize" | "tray" };
type Desktop = Preferences & { tray: boolean; startup: boolean | null };

export function SettingsPage({ showAlerts, children }: { showAlerts: boolean; children: React.ReactNode }) {
  const [data, setData] = useState<Desktop>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);

  useEffect(() => {
    if (isTauri()) void invoke<Desktop>("desktop_settings").then(setData, () => setError(true));
  }, []);

  const loaded = !!data;
  useEffect(() => {
    if (showAlerts && loaded) document.getElementById("alerts")?.scrollIntoView();
  }, [showAlerts, loaded]);

  async function save(change: Partial<Preferences> | boolean) {
    if (!data) return;
    setBusy(true);
    setError(false);
    try {
      setData(await invoke<Desktop>("save_settings", typeof change === "boolean"
        ? { startup: change } : { prefs: { closeToTray: data.closeToTray, game: data.game, muted: data.muted, ...change } }));
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }

  return <section className="preferences">
    <h1 tabIndex={-1}>Настройки лаунчера</h1>
    {children}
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
      <h2 id="alerts">Уведомления</h2>
      <p>История доступна по значку колокольчика. Когда лаунчер в фоне, уведомления также отправляются в систему.</p>
      {categories.map(([kind, title, description, Icon]) => <label key={kind}>
        <Icon /><span>{title}<small>{description}</small></span>
        <input type="checkbox" role="switch" checked={!data.muted.includes(kind)} disabled={busy}
          onChange={e => void save({ muted: e.target.checked
            ? data.muted.filter(item => item !== kind) : [...data.muted, kind] })} />
      </label>)}
    </>}
    <p role="status">{error ? "Не удалось прочитать или сохранить настройки." :
      data && (busy ? "Сохраняем…" : "Изменения сохраняются автоматически.")}</p>
  </section>;
}
