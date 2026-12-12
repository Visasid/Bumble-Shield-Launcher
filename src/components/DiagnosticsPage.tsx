import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { FileJson, Gamepad2, Globe, HardDrive, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { boundInstances, type Binding, type Prism } from "../prism";
import { channels, channelLabels } from "./PackCatalog";
import { formatBytes } from "./PackOperation";

const groups = {
  objects: ["Файлы сборок", "При следующей установке нужные файлы могут скачаться заново."],
  parts: ["Незавершённые загрузки", "Загрузку этих файлов придётся начать заново."],
  backgrounds: ["Обои", "Текущий фон останется до закрытия окна. При следующем запуске обои загрузятся с сайта."],
  catalog: ["Каталог", "Без связи с сайтом после перезапуска будут видны только локальные сборки."],
};
type Group = keyof typeof groups;
type Usage = { files: number; bytes: number };
type Report = {
  version: string; os: string; arch: string; available: number | null;
  prism: { connected: boolean; scanFailed: boolean; instances: number; launchable: number; brokenBindings: number } | null;
  cache: [Group, Usage | null][];
  events: { time: number; operation: string; result: string }[];
};
type Integrity = { files: number; missing: number; changed: number; customized: number; components: boolean };
const errors: Record<string, string> = {
  network: "Не удалось получить манифест с сайта.",
  unavailable: "Нет доступного манифеста или папки экземпляра.",
  outdated: "На сайте уже другой выпуск. Проверка этой версии недоступна.",
  signature: "Подпись манифеста не прошла проверку.",
  manifest: "Не удалось проверить формат манифеста.",
  storage: "Ошибка чтения или записи. Проверьте права доступа и обновите данные.",
  busy: "Идёт другая операция. Дождитесь её завершения.",
  unsafe_path: "Папка кеша или файл блокировки перенаправлены. Очистка остановлена.",
  context_changed: "Привязка или манифест изменились. Обновите данные.",
  exists: "Файл уже существует. Выберите новое имя.",
  extension: "Выберите файл с расширением .json.",
};

export function DiagnosticsPage({ prism, offline, checking, reload, blocked, openPrism }: {
  prism: Prism; offline: boolean; checking: boolean; reload: () => void; blocked: boolean; openPrism: () => void;
}) {
  const [report, setReport] = useState<Report>();
  const [busy, setBusy] = useState("");
  const [status, setStatus] = useState("");
  const [results, setResults] = useState<Record<string, string>>({});
  const [includeEvents, setIncludeEvents] = useState(true);
  const [preview, setPreview] = useState("");
  const [target, setTarget] = useState<{ group: Group; usage: Usage }>();
  const dialog = useRef<HTMLDialogElement>(null);

  async function run(label: string, task: () => Promise<string>) {
    setBusy(label);
    setStatus("");
    try { setStatus(await task()); }
    catch (error) { setStatus(errors[String(error)] ?? "Операция не выполнена. Обновите данные и повторите попытку."); }
    finally { setBusy(""); }
  }

  async function inspect() {
    setReport(await invoke<Report>("diagnose"));
    return "";
  }

  useEffect(() => {
    if (prism.native) void run("Проверяем настройки…", inspect);
  }, [prism.native]);

  function verify({ channel, variant, releaseId }: Binding, key: string) {
    void run("Сверяем файлы с подписанным манифестом…", async () => {
      setResults(previous => ({ ...previous, [key]: "" }));
      const result = await invoke<Integrity>("audit_pack", { channel, variant, releaseId });
      const summary = [
        `Проверено файлов — ${result.files}.`,
        result.changed || result.missing ? `Изменено — ${result.changed}, недоступно — ${result.missing}.` : "Обязательные файлы в порядке.",
        result.customized ? `Пользовательских настроек с отличиями — ${result.customized}.` : "",
        result.components ? "" : "Проверьте версию Minecraft и загрузчик.",
      ].join(" ");
      setResults(previous => ({ ...previous, [key]: summary }));
      return inspect();
    });
  }

  function confirm() {
    dialog.current?.close();
    if (target) {
      void run("Очищаем кеш…", async () => {
        const removed = await invoke<Usage>("clear_cache", { group: target.group });
        await inspect();
        return `Удалено файлов — ${removed.files} · ${formatBytes(removed.bytes)}`;
      });
    } else {
      void run("Сохраняем отчёт…", async () =>
        await invoke<boolean>("export_report", { preview }) ? "Отчёт сохранён." : "");
    }
  }

  function showReport() {
    void run("Составляем отчёт…", async () => {
      const text = await invoke<string>("preview_report", { includeEvents });
      setTarget(undefined);
      setPreview(text);
      dialog.current?.showModal();
      return "";
    });
  }

  if (!prism.native) return <p className="notice">Диагностика доступна в настольном приложении.</p>;
  const health = report?.prism;
  const bindings = channels.flatMap(channel => boundInstances(prism, channel).map(row => row.binding));
  const locked = Boolean(busy) || blocked;
  return <section className="diagnostics">
    <header className="section-head">
      <div><h1 tabIndex={-1}>Диагностика</h1>
        {report && <p>Bumble Shield {report.version} · {report.os} · {report.arch}</p>}
      </div>
      <button className="button" type="button" disabled={!!busy || checking} onClick={() => {
        reload(); void prism.refresh(); setResults({}); void run("Обновляем данные…", inspect);
      }}><RefreshCw size={15} /> Обновить</button>
    </header>
    {(busy || status) && <p className="notice diagnostic-status" role="status">{busy || status}</p>}
    {report && <>
      <div className="diagnostic-stats">
        <div><Globe /><span>Каталог сайта</span><strong>{checking ? "Проверка…" : offline ? "Нет связи" : "Доступен"}</strong></div>
        <div><Gamepad2 /><span>Prism Launcher</span><strong>{!health ? "Ошибка чтения" : !health.connected ? "Не найден" : health.scanFailed ? "Ошибка сканирования" : "Подключён"}</strong></div>
        <div><HardDrive /><span>Свободно на диске кеша</span><strong>{report.available === null ? "Нет данных" : formatBytes(report.available)}</strong></div>
      </div>
      <section className="prism-panel">
        <header className="section-head"><h2>Целостность сборок</h2>
          <button type="button" className="text-button" onClick={openPrism}>Открыть раздел Prism</button></header>
        {health?.connected && <p className="prism-note">Готовы к запуску {health.launchable} из {health.instances} · Недоступных привязок {health.brokenBindings}</p>}
        <p className="prism-note">{bindings.length ? "Проверка по подписанному манифесту доступна для текущего выпуска на сайте. Файлы останутся без изменений." : "Для проверки привяжите установленную сборку в разделе Prism."}</p>
        {bindings.map(binding => {
          const key = JSON.stringify([binding.instancePath, binding.channel, binding.variant, binding.releaseId]);
          return <div key={key} className="diagnostic-row">
            <div>{channelLabels[binding.channel]} · {binding.variant === "lite" ? "Lite" : "Основная"} · № {binding.releaseId}
              {results[key] && <p className="prism-note" role="status">{results[key]}</p>}</div>
            <button type="button" className="button" disabled={locked || offline} onClick={() => verify(binding, key)}>
              <ShieldCheck size={16}/> Проверить</button>
          </div>;
        })}
      </section>
      <section className="prism-panel">
        <h2>Кеш лаунчера</h2>
        <p className="prism-note">{blocked ? "Завершите операцию со сборкой или закройте план установки." : "Очистка сохраняет установленные сборки, миры и настройки."}</p>
        {report.cache.map(([group, usage]) => <div key={group} className="diagnostic-row">
          <div>{groups[group][0]}</div>
          <span>{usage ? formatBytes(usage.bytes) : "Недоступно"}</span>
          <button type="button" className="button" disabled={locked || !usage?.files}
            aria-label={`Очистить · ${groups[group][0]}`} onClick={() => {
              if (usage) { setTarget({group, usage}); dialog.current?.showModal(); }
            }}><Trash2 size={15} /> Очистить</button>
        </div>)}
      </section>
      <section className="prism-panel">
        <h2>Отчёт для поддержки</h2>
        <p className="prism-note">Версия, система, состояние Prism и объём кеша. Личные данные, пути и токены исключены. Отчёт сохраняется на компьютере.</p>
        <div className="prism-actions">
          <label><input type="checkbox" checked={includeEvents} onChange={e => setIncludeEvents(e.target.checked)} /> Журнал текущего сеанса ({report.events.length})</label>
          <button type="button" className="button play" disabled={!!busy} onClick={showReport}><FileJson size={16}/> Просмотреть отчёт</button>
        </div>
      </section>
    </>}
    <dialog className="diagnostic-dialog" ref={dialog} aria-labelledby="dialog-title">
      <h2 id="dialog-title">{target ? `Очистить «${groups[target.group][0]}»?` : "Диагностический отчёт"}</h2>
      {target ? <p>Будет удалено файлов — {target.usage.files} · {formatBytes(target.usage.bytes)}. {groups[target.group][1]}</p> :
        <pre>{preview}</pre>}
      <div className="prism-actions">
        <button type="button" className="button" onClick={() => dialog.current?.close()}>Отмена</button>
        <button type="button" className="button play" disabled={!!target && locked} onClick={confirm}>{target ? "Удалить файлы" : "Сохранить JSON"}</button>
      </div>
    </dialog>
  </section>;
}
