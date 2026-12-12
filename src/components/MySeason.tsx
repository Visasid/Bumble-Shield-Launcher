import { seasonFrame } from "./seasonFrame";
import { ArrowRight, ArrowUpRight, BarChart3, LogIn, UserRound } from "lucide-react";
import { useEffect, useState } from "react";
import { playerImage, readPlayer, type PlayerProfile, type SeasonTheme } from "../portal";
import { type PortalAccount } from "./AccountPage";

const numbers = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: 2 });

export function MySeason({ account, active, eternal, onProfile, onRanking }: {
  account: PortalAccount;
  active?: SeasonTheme;
  eternal: SeasonTheme;
  onProfile: (id: string) => void;
  onRanking: (id: string) => void;
}) {
  const [failedAvatar, setFailedAvatar] = useState(false);
  const [profile, setProfile] = useState<PlayerProfile>();
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const avatar = playerImage(account.nick, account.avatarUrl, "avatar");
  const { nick } = account;

  useEffect(() => {
    let mounted = true;
    void readPlayer(nick).then((data) => {
      if (mounted) setProfile(data);
    }, () => {
      if (mounted) setFailed(true);
    });
    return () => { mounted = false; };
  }, [nick, attempt]);

  const seasons: SeasonTheme[] = active && active.id !== eternal.id ? [active] : [];
  if (profile?.eternal || (!active && failed)) seasons.push(eternal);

  return seasons.map((season) => {
    const isEternal = season.id === eternal.id;
    const stats = isEternal ? profile?.eternal : profile?.stats.find(row => row.seasonId === season.id);
    const titleId = `my-season-${season.id}`;
    return (
      <section key={season.id} className="section prism-panel my-season stats-card"
        style={seasonFrame(season)} aria-labelledby={titleId}>
        <div className="my-season-heading">
          <span className="player-avatar" aria-hidden="true">
            {avatar && !failedAvatar
              ? <img src={avatar} alt="" width="44" height="44" referrerPolicy="no-referrer" onError={() => setFailedAvatar(true)} />
              : <UserRound size={20} />}
          </span>
          <div><h2 id={titleId}>{isEternal ? season.name : "Мой сезон"}</h2><p>{isEternal ? account.nick : `${account.nick} · ${season.name}`}</p></div>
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
          <p className="prism-note" role="status">{profile ? "У тебя пока нет результатов в этом сезоне." : "Загружаем результаты…"}</p>
        )}
        <div className="my-season-actions">
          <button className="button quiet" type="button" onClick={() => onProfile(season.id)}>Мой профиль <ArrowUpRight size={15} /></button>
          <button className="button quiet" type="button" onClick={() => onRanking(season.id)}>К рейтингу <ArrowRight size={15} /></button>
        </div>
      </section>
    );
  });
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
