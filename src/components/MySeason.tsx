import { ArrowRight, ArrowUpRight, BarChart3, LogIn, UserRound } from "lucide-react";
import { useEffect, useState } from "react";
import { playerImage, readPlayer, type PlayerStats, type SeasonTheme } from "../portal";
import { type PortalAccount } from "./AccountPage";

const numbers = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: 2 });

export function MySeason({ account, season, onProfile, onRanking }: {
  account: PortalAccount;
  season: SeasonTheme;
  onProfile: () => void;
  onRanking: () => void;
}) {
  const [failedAvatar, setFailedAvatar] = useState(false);
  const [stats, setStats] = useState<PlayerStats | null>();
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const avatar = playerImage(account.nick, account.avatarUrl, "avatar");
  const { id } = season;
  const { nick } = account;

  useEffect(() => {
    let active = true;
    void readPlayer(nick).then((profile) => {
      if (active) setStats(id === "eternal" ? profile.eternal : profile.stats.find((row) => row.seasonId === id) ?? null);
    }, () => {
      if (active) setFailed(true);
    });
    return () => { active = false; };
  }, [nick, id, attempt]);

  return (
    <section className="section prism-panel my-season" aria-labelledby="my-season-title">
      <div className="my-season-heading">
        <span className="player-avatar" aria-hidden="true">
          {avatar && !failedAvatar
            ? <img src={avatar} alt="" width="44" height="44" referrerPolicy="no-referrer" onError={() => setFailedAvatar(true)} />
            : <UserRound size={20} />}
        </span>
        <div><h2 id="my-season-title">Мой сезон</h2><p>{account.nick} · {season.name}</p></div>
      </div>
      {stats ? (
        <dl className="my-season-metrics">
          <div><dt>Место</dt><dd>{numbers.format(stats.place)}</dd></div>
          <div><dt>Очки</dt><dd>{numbers.format(stats.score)}</dd></div>
          <div><dt>Часы</dt><dd>{numbers.format(stats.hours)}</dd></div>
        </dl>
      ) : failed ? (
        <p className="prism-note" role="status">Не удалось загрузить результаты.{" "}
          <button className="text-button" type="button" onClick={() => {
            setFailed(false);
            setAttempt((count) => count + 1);
          }}>Повторить</button>
        </p>
      ) : (
        <p className="prism-note" role="status">{stats === null ? "У тебя пока нет результатов в этом сезоне." : "Загружаем результаты…"}</p>
      )}
      <div className="my-season-actions">
        <button className="button quiet" type="button" onClick={onProfile}>Мой профиль <ArrowUpRight size={15} /></button>
        <button className="button quiet" type="button" onClick={onRanking}>К рейтингу <ArrowRight size={15} /></button>
      </div>
    </section>
  );
}

export function MySeasonSignIn({ onAccount }: { onAccount: () => void }) {
  return (
    <section className="section prism-panel my-season my-season-guest" aria-labelledby="my-season-title">
      <div className="my-season-heading">
        <span className="player-avatar" aria-hidden="true"><BarChart3 size={20} /></span>
        <div><h2 id="my-season-title">Мой сезон</h2><p>Войди, чтобы увидеть своё место и очки.</p></div>
      </div>
      <button className="button quiet" type="button" onClick={onAccount}><LogIn size={16} /> Войти в аккаунт</button>
    </section>
  );
}
