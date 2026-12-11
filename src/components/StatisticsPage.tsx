import { useEffect, useRef, useState, type CSSProperties, type FormEvent } from "react";
import { ArrowLeft, ArrowUpRight, CircleAlert, Clock, RefreshCw, Search, Skull, Sparkles, Trophy, UserRound } from "lucide-react";
import {
  playerImage, playerImageUrl, playerNick, portalErrorStatus, readPlayer, readStandings,
  type Catalog, type PlayerProfile, type PlayerStats,
} from "../portal";
import { formatDate, SeasonIcon } from "./PackCatalog";

const numbers = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: 2 });

type Remote<T> =
  | { kind: "loading" }
  | { kind: "ready"; data: T }
  | { kind: "error"; cause: unknown };

function useLookup<T>(read: (key: string) => Promise<T>, key: string) {
  const [state, setState] = useState<Remote<T>>({ kind: "loading" });
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let active = true;
    void read(key).then(
      (data) => { if (active) setState({ kind: "ready", data }); },
      (cause: unknown) => { if (active) setState({ kind: "error", cause }); },
    );
    return () => { active = false; };
  }, [read, key, attempt]);

  function retry() {
    setState({ kind: "loading" });
    setAttempt((count) => count + 1);
  }
  return { state, retry };
}

function LookupError({ cause, notFound, retry }: { cause: unknown; notFound: string; retry: () => void }) {
  const status = portalErrorStatus(cause);
  const message = status === 404 ? notFound
    : cause === "invalid_response" || cause instanceof SyntaxError ? "Сайт вернул данные в неожиданном формате."
    : "Не удалось получить данные с сайта. Проверьте подключение и повторите попытку.";
  return (
    <div className="notice lookup-error" role="alert">
      <CircleAlert size={19} /> <p>{message}</p>
      {status !== 404 && <button className="button" type="button" onClick={retry}>Повторить</button>}
    </div>
  );
}

export function StatisticsPage({ seasons, initialNick, initialSeason, ownNick }: {
  seasons?: Catalog["seasons"]; initialNick?: string; initialSeason?: string; ownNick?: string;
}) {
  const [chosenSeason, setChosenSeason] = useState(initialSeason);
  const [lookup, setLookup] = useState(initialNick ? { nick: initialNick, request: 1 } : undefined);
  const [query, setQuery] = useState(initialNick ?? "");
  const [invalid, setInvalid] = useState(false);
  const profileHeading = useRef<HTMLHeadingElement>(null);
  const seasonSelect = useRef<HTMLSelectElement>(null);
  const shouldRefocus = useRef(false);
  const knownSeason = chosenSeason === "eternal" || seasons?.seasons.some(({ id }) => id === chosenSeason);
  const seasonId = (knownSeason ? chosenSeason : seasons?.currentId) ?? "eternal";
  const seasonName = seasons?.seasons.find(({ id }) => id === seasonId)?.name ?? "Вечный сервер";

  useEffect(() => {
    if (lookup) profileHeading.current?.focus();
    else if (shouldRefocus.current) {
      shouldRefocus.current = false;
      seasonSelect.current?.focus();
    }
  }, [lookup]);

  function openPlayer(nick: string) {
    setQuery(nick);
    setInvalid(false);
    setLookup((last) => ({ nick, request: (last?.request ?? 0) + 1 }));
  }

  function search(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const nick = query.trim();
    setInvalid(!playerNick.test(nick));
    if (playerNick.test(nick)) openPlayer(nick);
  }

  return (
    <section className="section statistics-page" aria-labelledby="statistics-title">
      <header className="section-head page-heading">
        <h1 id="statistics-title" tabIndex={-1}>Статистика</h1>
      </header>
      <form className="player-search" onSubmit={search}>
        <div className="search-field">
          <label htmlFor="player-nick">Ник игрока</label>
          <input id="player-nick" type="search" placeholder="Введите точный ник" value={query}
            spellCheck={false} autoComplete="off" aria-invalid={invalid}
            aria-describedby={invalid ? "nick-format" : undefined}
            onChange={(event) => { setQuery(event.target.value); setInvalid(false); }} />
        </div>
        <button type="submit" className="button play"><Search size={17} /> Найти игрока</button>
        {invalid && <p id="nick-format" className="player-error" role="alert">Введите от 3 до 16 латинских букв, цифр или подчёркиваний.</p>}
      </form>
      {lookup ? (
        <section className="player-result" aria-labelledby="player-title">
          <button className="text-button back-to-standings" type="button" onClick={() => {
            shouldRefocus.current = true;
            setLookup(undefined);
          }}><ArrowLeft size={16} /> К рейтингу</button>
          <h2 id="player-title" className="visually-hidden" ref={profileHeading} tabIndex={-1}>Профиль игрока {lookup.nick}</h2>
          <ProfilePane key={lookup.request} nick={lookup.nick} seasons={seasons} />
        </section>
      ) : (
        <section aria-labelledby="ranking-title">
          <div className="leaderboard-head">
            <h2 id="ranking-title">Рейтинг игроков</h2>
            <div className="search-field">
              <label htmlFor="rating-season">Сезон рейтинга</label>
              <select id="rating-season" ref={seasonSelect} value={seasonId}
                onChange={(event) => setChosenSeason(event.target.value)}>
                <option value="eternal">Вечный сервер</option>
                {seasons?.seasons.map((season) => <option key={season.id} value={season.id}>{season.name}</option>)}
              </select>
            </div>
          </div>
          <Leaderboard key={seasonId} seasonId={seasonId} seasonName={seasonName} ownNick={ownNick} onPlayer={openPlayer} />
        </section>
      )}
    </section>
  );
}

function Leaderboard({ seasonId, seasonName, ownNick, onPlayer }: {
  seasonId: string; seasonName: string; ownNick?: string; onPlayer: (nick: string) => void;
}) {
  const { state, retry } = useLookup(readStandings, seasonId);
  if (state.kind === "loading") return <p className="notice" role="status">Загружаем рейтинг…</p>;
  if (state.kind === "error") return <LookupError cause={state.cause} notFound="Этот сезон больше недоступен. Выберите другой." retry={retry} />;
  if (!state.data.players.length) return <p className="notice">В этом сезоне пока нет записей рейтинга.</p>;
  return (
    <div className="prism-panel leaderboard">
      <div className="ranking-actions">
        <button type="button" className="text-button" onClick={retry}><RefreshCw size={14} /> Обновить рейтинг</button>
      </div>
      <div className="ranking-scroll" tabIndex={0} role="region" aria-label="Таблица рейтинга">
        <table className="ranking-table">
          <caption>{seasonName} <span>· Игроков {numbers.format(state.data.players.length)}</span></caption>
          <thead><tr>
            <th scope="col">Место</th><th scope="col">Игрок</th><th scope="col">Часы</th>
            <th scope="col">Смерти</th><th scope="col">Очки</th>
          </tr></thead>
          <tbody>
            {state.data.players.map((player) => {
              const ownRow = ownNick?.toLowerCase() === player.nick.toLowerCase();
              return (
                <tr key={player.nick} className={ownRow ? "ranking-self" : undefined}>
                  <td>{numbers.format(player.place)}</td>
                  <th scope="row"><button type="button" className="player-link"
                    onClick={() => onPlayer(player.nick)}><RankingAvatar nick={player.nick} />{player.nick} <ArrowUpRight size={14} /></button>
                    {ownRow && <span className="ranking-self-label">Ты</span>}</th>
                  <td>{numbers.format(player.hours)}</td><td>{numbers.format(player.deaths)}</td>
                  <td className="ranking-score">{numbers.format(player.score)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function RankingAvatar({ nick }: { nick: string }) {
  const [status, setStatus] = useState<"loading" | "ready" | "failed">("loading");
  const url = playerImageUrl(nick, "avatar");
  return (
    <span className="player-avatar ranking-avatar" aria-hidden="true">
      {status !== "ready" && <UserRound size={16} />}
      {url && status !== "failed" && <img src={url} alt="" width="28" height="28"
        className={status === "loading" ? "avatar-loading" : undefined}
        loading="lazy" decoding="async" referrerPolicy="no-referrer"
        onLoad={() => setStatus("ready")} onError={() => setStatus("failed")} />}
    </span>
  );
}

function ProfilePane({ nick, seasons }: { nick: string; seasons?: Catalog["seasons"] }) {
  const { state, retry } = useLookup(readPlayer, nick);
  if (state.kind === "loading") return <p className="notice" role="status">Загружаем профиль…</p>;
  if (state.kind === "error") return <LookupError cause={state.cause} notFound={`Игрок «${nick}» не найден. Проверьте ник и попробуйте ещё раз.`} retry={retry} />;
  return <PlayerCard profile={state.data} seasons={seasons} />;
}

function color(value?: string | null) {
  return value && /^#[\da-f]{6}$/i.test(value) ? value : undefined;
}

function PlayerCard({ profile, seasons }: { profile: PlayerProfile; seasons?: Catalog["seasons"] }) {
  const [skinFailed, setSkinFailed] = useState(false);
  const skin = playerImage(profile.nick, profile.skinPreviewUrl, "body");
  const order = new Map(seasons?.seasons.map((season, index) => [season.id, { season, index }]));
  const records = [...profile.stats].sort((a, b) => (
    (order.get(a.seasonId)?.index ?? order.size) - (order.get(b.seasonId)?.index ?? order.size)
  ));
  return (
    <article className="player-profile">
      <div className="profile-sidebar">
        <section className="prism-panel player-identity" style={{ "--rank-color": color(profile.rank?.color) } as CSSProperties}>
          <h2>{profile.nick}</h2>
          {profile.rank && <p className="player-rank"><span aria-hidden="true" /> {profile.rank.name}</p>}
          <div className="skin-preview">
            {skin && !skinFailed
              ? <img src={skin} alt={`Скин игрока ${profile.nick}`} width="112" height="269"
                  referrerPolicy="no-referrer" onError={() => setSkinFailed(true)} />
              : <p className="prism-note">Изображение скина недоступно.</p>}
          </div>
          <p className="registration-date">Дата регистрации<br /><time dateTime={profile.registeredAt}>{formatDate(profile.registeredAt)}</time></p>
        </section>
        {profile.eternal && <StatsCard name="Вечный сезон" stats={profile.eternal} theme={seasons?.eternal} />}
      </div>
      <section className="profile-stats" aria-labelledby="season-stats-title">
        <h2 id="season-stats-title">Статистика по сезонам</h2>
        {records.map((stats) => {
          const season = order.get(stats.seasonId)?.season;
          const dates = season && (season.ends ? `${formatDate(season.starts)} — ${formatDate(season.ends)}` : `С ${formatDate(season.starts)}`);
          return <StatsCard key={stats.seasonId} name={season?.name ?? `Сезон ${stats.seasonId}`}
            stats={stats} theme={season} dates={dates} current={stats.seasonId === seasons?.currentId} />;
        })}
        {records.length === 0 && <p className="notice">Статистики по сезонам пока нет.</p>}
      </section>
    </article>
  );
}

const metrics = [
  { field: "place", label: "Место в топе", Icon: Trophy },
  { field: "score", label: "Счёт", Icon: Sparkles },
  { field: "hours", label: "Наигранные часы", Icon: Clock },
  { field: "deaths", label: "Смерти", Icon: Skull },
] as const;

function StatsCard({ name, stats, theme, dates, current }: {
  name: string;
  stats: PlayerStats;
  theme?: Catalog["seasons"]["eternal"];
  dates?: string;
  current?: boolean;
}) {
  const colors = { "--frame-start": color(theme?.color1), "--frame-end": color(theme?.color2) } as CSSProperties;
  return (
    <article className={`prism-panel stats-card${current ? " current-season" : ""}`} style={colors}>
      <header className="profile-season-head">
        {dates && <SeasonIcon season={theme} channel="regular" />}
        <div>
          {current && <small>Текущий сезон</small>}
          <h3>{name}</h3>
          {dates && <small>{dates}</small>}
        </div>
      </header>
      <dl className="profile-metrics">
        {metrics.map(({ field, label, Icon }) => (
          <div className={`metric-${field}`} key={field}>
            <dt><Icon size={15} aria-hidden="true" /> {label}</dt><dd>{numbers.format(stats[field])}</dd>
          </div>
        ))}
      </dl>
    </article>
  );
}
