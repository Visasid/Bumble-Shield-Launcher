import { Channel as Events, invoke } from "@tauri-apps/api/core";
import { CircleAlert, Download, HardDrive, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Channel } from "../portal";
import type { Variant } from "../prism";

export type PackSelection = { channel: Channel; variant: Variant; releaseId: number; title: string };

interface Plan {
  id: number;
  downloadBytes: number;
  installBytes: number;
  reuseFiles: number;
  files: number;
  adopt: boolean;
  sideBySide: boolean;
  inPlace: boolean;
  removed: number;
  minecraft: string;
  loader: string;
}

interface Progress {
  stage: "preparing" | "downloading" | "publishing";
  filesDone: number;
  files: number;
  networkBytes: number;
  downloadBytes: number;
}

const errorLabels: Record<string, string> = {
  already_running: "Закройте Minecraft и Prism Launcher. Если состояние игры неизвестно, закройте остальные процессы Java и повторите проверку.",
  conflict: "Файл игрока совпадает по пути с новым файлом сборки. Обновление остановлено, чтобы сохранить ваши изменения.",
  unavailable: "Выпуск изменился или манифест недоступен. Обновите каталог.",
  manifest: "Манифест содержит неподдерживаемый формат или небезопасные пути.",
  signature: "Подпись манифеста не прошла проверку.",
  network: "Загрузка прервалась. Повторите попытку, чтобы продолжить её с сохранённых файлов.",
  hash: "Контрольная сумма загруженного файла не совпала.",
  storage: "Не удалось прочитать или записать файлы. Проверьте права доступа.",
  unsafe_path: "Путь содержит ссылку или перенаправление. Проверьте папки лаунчера.",
  space: "Недостаточно свободного места для загрузки и нового экземпляра.",
  busy: "Лаунчер уже обрабатывает другую операцию со сборкой.",
  cancelled: "Операция отменена. Загруженные файлы можно использовать при повторе.",
  downgrade: "Каталог указывает на более ранний выпуск. Для отката выберите предыдущий экземпляр.",
  context_changed: "Пути или привязка Prism изменились. Рассчитайте план заново.",
  missing_installation: "Подключите Prism Launcher и откройте его, чтобы создать папку экземпляров.",
  instance_unavailable: "Папка экземпляров недоступна. Проверьте расположение в Prism Launcher.",
  missing_instance: "Предыдущий экземпляр не найден.",
  registration_failed: "Экземпляр готов в Prism. Выберите его в списке и привяжите вручную.",
};

function errorMessage(cause: unknown) {
  return (typeof cause === "string" && errorLabels[cause]) || "Не удалось выполнить операцию со сборкой.";
}

export function formatBytes(size: number) {
  if (size < 1024) return `${size} Б`;
  if (size < 1024 ** 2) return `${(size / 1024).toLocaleString("ru-RU", { maximumFractionDigits: 1 })} КБ`;
  if (size < 1024 ** 3) return `${(size / 1024 ** 2).toLocaleString("ru-RU", { maximumFractionDigits: 1 })} МБ`;
  return `${(size / 1024 ** 3).toLocaleString("ru-RU", { maximumFractionDigits: 2 })} ГБ`;
}

export function usePackOperation(onChanged: () => void, offline: boolean) {
  const [selection, setSelection] = useState<PackSelection>();
  const [plan, setPlan] = useState<Plan>();
  const [progress, setProgress] = useState<Progress>();
  const [phase, setPhase] = useState<"checking" | "ready" | "working" | "complete" | "error" | "rollback">();
  const [notice, setNotice] = useState<string>();
  const [cancelPending, setCancelPending] = useState(false);
  const panelTitle = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    if (phase === "ready") panelTitle.current?.focus();
  }, [phase]);

  const busy = phase === "checking" || phase === "working" || phase === "rollback";

  async function prepare(pick: PackSelection) {
    setSelection(pick);
    setPlan(undefined);
    setProgress(undefined);
    setNotice(undefined);
    setCancelPending(false);
    setPhase("checking");
    try {
      setPlan(await invoke<Plan>("plan_pack", { channel: pick.channel, variant: pick.variant, releaseId: pick.releaseId }));
      setPhase("ready");
    } catch (error) {
      setNotice(errorMessage(error));
      setPhase("error");
    }
  }

  async function apply() {
    if (!plan) return;
    const events = new Events<Progress>();
    events.onmessage = setProgress;
    setPhase("working");
    setCancelPending(false);
    try {
      await invoke("apply_pack", { id: plan.id, progress: events });
      setPhase("complete");
      setNotice(plan.adopt ? "Существующий экземпляр проверен и привязан." : "Экземпляр готов к запуску в Prism.");
      onChanged();
    } catch (error) {
      setNotice(errorMessage(error));
      setPhase("error");
      if (error === "registration_failed") onChanged();
    }
  }

  async function rollback(channel: Channel, variant: Variant) {
    setSelection(undefined);
    setProgress(undefined);
    setPhase("rollback");
    setNotice(undefined);
    try {
      await invoke("rollback_pack", { channel, variant });
      setNotice("Предыдущий экземпляр снова привязан к сборке.");
      setPhase("complete");
      onChanged();
    } catch (error) {
      setNotice(errorMessage(error));
      setPhase("error");
    }
  }

  async function cancel() {
    setCancelPending(true);
    try {
      await invoke("cancel_pack");
    } catch (error) {
      setCancelPending(false);
      setNotice(errorMessage(error));
    }
  }

  const downloaded = progress?.networkBytes ?? 0;
  const estimate = progress?.downloadBytes ?? plan?.downloadBytes ?? 0;
  const stageLabel = progress?.stage === "publishing" ? "Регистрируем экземпляр…"
    : progress?.stage === "downloading" ? "Скачиваем файлы…" : "Готовим экземпляр…";

  return {
    busy, prepared: phase === "ready", prepare, rollback,
    panel: phase && (
      <section className={`prism-panel pack-operation${busy ? " is-active" : ""}`} aria-label="Операция со сборкой">
        <div className="section-head">
          <div>
            <h2 ref={panelTitle} tabIndex={-1}>{selection?.title ?? "Откат сборки"}</h2>
            {selection && <p>{selection.variant === "lite" ? "Lite · " : ""}Выпуск {selection.releaseId}</p>}
          </div>
          {!busy && (
            <button type="button" className="button quiet" aria-label="Закрыть" onClick={() => setPhase(undefined)}>
              <X size={16} />
            </button>
          )}
        </div>
        {phase === "checking" && <p role="status">Проверяем подпись манифеста и локальные файлы…</p>}
        {phase === "rollback" && <p role="status">Возвращаем привязку…</p>}
        {phase === "ready" && plan && (
          <>
            <dl className="release-details">
              <div><dt>Предстоит скачать</dt><dd>{formatBytes(plan.downloadBytes)}</dd></div>
              <div><dt>Размер нового экземпляра</dt><dd>{plan.adopt ? "Используется существующий" : formatBytes(plan.installBytes)}</dd></div>
            </dl>
            <p className="prism-note">Minecraft {plan.minecraft} · Загрузчик {plan.loader} · Совпавших файлов {plan.reuseFiles} из {plan.files}</p>
            {plan.inPlace && <p className="prism-note">Обновление в текущей папке. Устаревших файлов к удалению — {plan.removed}. Миры, настройки и личные файлы будут перенесены. Прежняя копия останется для отката. Закройте Minecraft и Prism Launcher до завершения обновления.</p>}
            {plan.sideBySide && (
              <p className="prism-note">Новый экземпляр будет установлен рядом. Миры, настройки и сторонние моды останутся в прежнем экземпляре.</p>
            )}
            {offline && plan.downloadBytes > 0 && <p className="prism-note">Дождитесь подключения к сайту для загрузки файлов.</p>}
            <button type="button" className="button play pack-button" disabled={offline && plan.downloadBytes > 0} onClick={() => void apply()}>
              {plan.adopt ? <HardDrive size={16} /> : <Download size={16} />}
              {plan.adopt ? "Подтвердить привязку" : plan.inPlace ? "Обновить на месте" : plan.sideBySide ? "Установить рядом" : "Установить сборку"}
            </button>
          </>
        )}
        {phase === "working" && (
          <div className="pack-status">
            <p role="status">{stageLabel}</p>
            <progress aria-label="Подготовлено файлов"
              max={Math.max(1, progress?.files ?? plan?.files ?? 1)} value={progress?.filesDone} />
            <span>{progress?.filesDone ?? 0} из {progress?.files ?? plan?.files ?? 0} файлов · Загружено {formatBytes(downloaded)}
              {estimate > 0 && downloaded <= estimate ? ` из примерно ${formatBytes(estimate)}` : ""}</span>
          </div>
        )}
        {busy && phase !== "rollback" && progress?.stage !== "publishing" && (
          <button type="button" className="button quiet pack-button" disabled={cancelPending} onClick={() => void cancel()}>
            {cancelPending ? "Отменяем…" : "Отменить"}
          </button>
        )}
        {notice && <p className="pack-notice" role={phase === "error" ? "alert" : "status"}>
          {phase === "error" && <CircleAlert size={17} />} {notice}
        </p>}
        {phase === "error" && selection && (
          <button type="button" className="button quiet pack-button" onClick={() => void prepare(selection)}>Рассчитать заново</button>
        )}
      </section>
    ),
  };
}
