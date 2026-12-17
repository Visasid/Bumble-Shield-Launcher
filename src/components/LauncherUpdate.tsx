import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";

type Offer = { version: string; size: number; notes: string };
const errors: Record<string, string> = {
  unsupported: "Для этой сборки используйте ручное обновление или менеджер пакетов.",
  busy: "Дождитесь окончания текущей операции.",
  signature: "Не удалось подтвердить подпись обновления. Установка остановлена.",
  invalid: "Данные обновления не прошли проверку.",
  memory: "Недостаточно оперативной памяти для обновления. Закройте лишние приложения и повторите попытку.",
  disk: "Не удалось установить обновление. Проверьте свободное место и права доступа.",
  rollback: "Новая версия не запустилась. Восстановлена предыдущая версия.",
  recovery: "Не удалось вернуть EXE. Сохраните previous.exe из папки .bumble-update- рядом с лаунчером.",
};

export function useLauncherUpdate() {
  const [offer, setOffer] = useState<Offer>();
  const [message, setMessage] = useState("");
  const [checking, setChecking] = useState(false);
  const [received, setReceived] = useState<number>();
  const [later, setLater] = useState(false);

  async function check() {
    setChecking(true);
    setMessage("");
    setLater(false);
    try {
      const next = await invoke<Offer | null>("check_launcher_update");
      setOffer(next ?? undefined);
      if (!next) setMessage("Новых выпусков пока нет.");
    } catch (error) {
      setMessage(errors[String(error)] ?? "Не удалось связаться с GitHub. Повторите проверку позже.");
    } finally {
      setChecking(false);
    }
  }
  useEffect(() => {
    if (!isTauri()) return;
    void invoke("launcher_ready").catch(() => {});
    void check();
  }, []);

  async function install() {
    if (!offer) return;
    const progress = new Channel<number>();
    progress.onmessage = setReceived;
    setReceived(0);
    try {
      await invoke("install_launcher_update", { version: offer.version, progress });
    } catch (error) {
      setReceived(undefined);
      setOffer(undefined);
      setMessage(errors[String(error)] ?? "Загрузка прервана. Проверьте соединение и повторите попытку.");
    }
  }
  return { offer, message, checking, received, later, check, install, postpone: () => setLater(true) };
}

export function LauncherUpdate({ update, blocked }: { update: ReturnType<typeof useLauncherUpdate>; blocked: boolean }) {
  const { offer, checking, received, message, later } = update;
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (received !== undefined && !dialog.current?.open) dialog.current?.showModal();
  }, [received]);
  if (!isTauri()) return null;
  return <section className="launcher-update">
    <strong>Обновление лаунчера · {__APP_VERSION__}</strong>
    <p role="status">{checking ? "Проверяем выпуски…" : offer
      ? `Доступна версия ${offer.version} · ${(offer.size / 1048576).toFixed(1)} МБ` : message}</p>
    {offer && <p className="update-notes">{offer.notes}</p>}
    {offer && blocked && <p>Завершите текущую операцию перед перезапуском.</p>}
    <div className="prism-actions">
      {offer ? <>
        <button className="button play" disabled={blocked || received !== undefined} onClick={update.install}>Обновить и перезапустить</button>
        {!later && <button className="button quiet" onClick={update.postpone}>Позже</button>}
      </> : <button className="button quiet" disabled={checking} onClick={update.check}>Проверить обновления</button>}
    </div>
    {offer && received !== undefined && <dialog ref={dialog} onCancel={e => e.preventDefault()} aria-label="Обновление лаунчера">
      <p>{received < offer.size ? `Загружаем обновление · ${Math.floor(received / offer.size * 100)}%` : "Проверяем файл и перезапускаем лаунчер…"}</p>
      <progress value={received} max={offer.size} />
    </dialog>}
  </section>;
}
