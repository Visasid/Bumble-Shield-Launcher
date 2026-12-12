import { invoke, isTauri } from "@tauri-apps/api/core";
import { ArrowUpRight, LogIn, LogOut, UserRound } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { playerImage, type PlayerProfile } from "../portal";

export type PortalAccount = Pick<PlayerProfile, "nick" | "rank" | "avatarUrl"> & { id: string };
type Action = "status" | "login" | "logout";

const errors: Record<string, string> = {
  busy: "Аккаунт уже обрабатывается в другом окне. Повторите проверку.",
  callback: "Не удалось открыть локальный адрес для завершения входа.",
  open_browser: "Не удалось открыть системный браузер.",
  vault: "Хранилище учётных данных ОС недоступно. Разблокируйте его и повторите проверку.",
  cancelled: "Вход отменён.",
  denied: "Доступ отклонён в браузере.",
  timed_out: "Время ожидания входа истекло. Начните вход заново.",
  already_signed_in: "В хранилище уже есть сессия. Проверьте её или выйдите из аккаунта.",
  expired: "Код или сессия больше не действуют. Проверьте аккаунт и повторите вход.",
  network: "Нет связи с сайтом. Проверьте подключение и повторите попытку.",
  unavailable: "Вход на сайте временно недоступен.",
  protocol: "Сайт вернул неожиданный ответ. Повторите проверку аккаунта.",
};

export function useAccount() {
  const native = isTauri();
  const inFlight = useRef(false);
  const [profile, setProfile] = useState<PortalAccount | null | undefined>();
  const [action, setAction] = useState<Action>();
  const [error, setError] = useState<string>();
  const run = useCallback(async (action: Action) => {
    if (!native || inFlight.current) return;
    inFlight.current = true;
    setAction(action);
    setError(undefined);
    try {
      if (action === "logout") {
        await invoke("account_logout");
        setProfile(null);
      } else {
        setProfile(await invoke<PortalAccount | null>(`account_${action}`));
      }
    } catch (cause) {
      setError(typeof cause === "string" ? errors[cause] ?? "Операция с аккаунтом не выполнена."
        : "Операция с аккаунтом не выполнена.");
    } finally {
      setAction(undefined);
      inFlight.current = false;
    }
  }, [native]);

  useEffect(() => { void run("status"); }, [run]);

  return { native, profile, action, error, run, cancel: () => void invoke("account_cancel") };
}

export function AccountPage({ offline, account, onProfile }: { offline: boolean; account: ReturnType<typeof useAccount>; onProfile: (nick: string) => void }) {
  const { native, profile, action, error, run, cancel } = account;
  const avatar = profile && playerImage(profile.nick, profile.avatarUrl, "avatar");
  const [failedAvatar, setFailedAvatar] = useState<string>();
  return (
    <section className="section" aria-labelledby="account-title">
      <header className="section-head page-heading">
        <h1 id="account-title" tabIndex={-1}>Аккаунт Bumble Shield</h1>
      </header>
      {!native ? <p className="notice">Вход через сайт доступен в настольном лаунчере.</p> : (
        <div className="prism-panel account-panel">
          {profile ? (
            <div className="account-identity">
              <span className="player-avatar" aria-hidden="true">
                {avatar && avatar !== failedAvatar
                  ? <img width="44" height="44" alt="" src={avatar} referrerPolicy="no-referrer" onError={() => setFailedAvatar(avatar)} />
                  : <UserRound size={22} />}
              </span>
              <div><h2>{profile.nick}</h2>{profile.rank && <p className="prism-note">{profile.rank.name}</p>}</div>
            </div>
          ) : (
            <p className="prism-note">{offline ? "Для входа нужна связь с сайтом." : "Подтвердите вход на сайте Bumble Shield в системном браузере."}</p>
          )}
          <div className="prism-actions">
            {profile ? (
              <button type="button" className="button play" disabled={offline} onClick={() => onProfile(profile.nick)}>
                Открыть мой профиль <ArrowUpRight size={16} />
              </button>
            ) : (
              <button type="button" className="button play" disabled={offline || Boolean(action)} onClick={() => void run("login")}>
                <LogIn size={16} /> Войти через сайт
              </button>
            )}
            {action === "login" ? (
              <button type="button" className="button" onClick={cancel}>Отменить вход</button>
            ) : (
              (profile || error) && <button type="button" className="button" disabled={Boolean(action)} onClick={() => void run("logout")}>
                <LogOut size={16} /> Выйти
              </button>
            )}
            {(profile || error) && <button type="button" className="text-button" disabled={Boolean(action)} onClick={() => void run("status")}>
              Проверить сессию
            </button>}
          </div>
          {action && <p className="prism-note" role="status">{
            action === "login" ? "Ожидаем подтверждение в браузере…" : action === "status" ? "Проверяем сессию…" : "Завершаем сессию…"
          }</p>}
          {error && <p className="player-error account-error" role="alert">{error}</p>}
        </div>
      )}
    </section>
  );
}
