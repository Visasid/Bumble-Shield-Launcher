import { useEffect, useRef, useState, type CSSProperties, type FormEvent } from "react";
import { ArrowLeft, ArrowUpRight, CircleAlert, RefreshCw, Search, UserRound } from "lucide-react";
import {
  playerImage, playerNick, portalErrorStatus, readPlayer, readStandings,
  type Catalog, type PlayerProfile, type PlayerStats,
} from "../portal";
import { formatDate } from "./PackCatalog";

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

export function StatisticsPage({ seasons }: { seasons?: Catalog["seasons"] }) {
  const [chosenSeason, setChosenSeason] = useState<string>();
  const [lookup, setLookup] = useState<{ nick: string; request: number }>();
  const [query, setQuery] = useState("");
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
          <ProfilePane key={lookup.request} nick={lookup.nick} seasons={seasons?.seasons ?? []} />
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
          <Leaderboard key={seasonId} seasonId={seasonId} seasonName={seasonName} onPlayer={openPlayer} />
        </section>
      )}
    </section>
  );
}

function Leaderboard({ seasonId, seasonName, onPlayer }: {
  seasonId: string; seasonName: string; onPlayer: (nick: string) => void;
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
            {state.data.players.map((player) => (
              <tr key={player.nick}>
                <td>{numbers.format(player.place)}</td>
                <th scope="row"><button type="button" className="player-link"
                  onClick={() => onPlayer(player.nick)}>{player.nick} <ArrowUpRight size={14} /></button></th>
                <td>{numbers.format(player.hours)}</td><td>{numbers.format(player.deaths)}</td>
                <td className="ranking-score">{numbers.format(player.score)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function ProfilePane({ nick, seasons }: { nick: string; seasons: Catalog["seasons"]["seasons"] }) {
  const { state, retry } = useLookup(readPlayer, nick);
  if (state.kind === "loading") return <p className="notice" role="status">Загружаем профиль…</p>;
  if (state.kind === "error") return <LookupError cause={state.cause} notFound={`Игрок «${nick}» не найден. Проверьте ник и попробуйте ещё раз.`} retry={retry} />;
  return <PlayerCard profile={state.data} seasons={seasons} />;
}

function PlayerCard({ profile, seasons }: { profile: PlayerProfile; seasons: Catalog["seasons"]["seasons"] }) {
  const [avatarFailed, setAvatarFailed] = useState(false);
  const [skinFailed, setSkinFailed] = useState(false);
  const avatar = playerImage(profile.nick, profile.avatarUrl, "avatar");
  const skin = playerImage(profile.nick, profile.skinPreviewUrl, "body");
  const order = new Map(seasons.map((season, index) => [season.id, index]));
  const rankColor = /^#[\da-f]{6}$/i.test(profile.rank?.color ?? "") ? profile.rank?.color : undefined;
  const records = [...profile.stats].sort((a, b) => (
    (order.get(a.seasonId) ?? seasons.length) - (order.get(b.seasonId) ?? seasons.length)
  ));
  return (
    <article className="player-profile">
      <div className="prism-panel player-identity">
        <div className="player-identity-head">
          <span className="player-avatar" aria-hidden="true">
            {avatar && !avatarFailed
              ? <img src={avatar} alt="" width="44" height="44" referrerPolicy="no-referrer" onError={() => setAvatarFailed(true)} />
              : <UserRound size={24} />}
          </span>
          <div>
            <h3>{profile.nick}</h3>
            {profile.rank && <span className="player-rank" style={{ "--rank-color": rankColor } as CSSProperties}>{profile.rank.name}</span>}
          </div>
        </div>
        <p className="prism-note">На портале с {formatDate(profile.registeredAt)}</p>
        <div className="skin-preview">
          {skin && !skinFailed
            ? <img src={skin} alt={`Скин игрока ${profile.nick}`} width="112" height="269"
                referrerPolicy="no-referrer" onError={() => setSkinFailed(true)} />
            : <p className="prism-note">Изображение скина недоступно.</p>}
        </div>
      </div>
      <section className="profile-stats" aria-label="Показатели игрока">
        {profile.eternal && <StatsCard name="Вечный сервер" stats={profile.eternal} />}
        {records.map((stats) => (
          <StatsCard key={stats.seasonId} name={seasons[order.get(stats.seasonId) ?? -1]?.name ?? `Сезон ${stats.seasonId}`} stats={stats} />
        ))}
        {!profile.eternal && records.length === 0 && <p className="notice">У игрока пока нет записей рейтинга.</p>}
      </section>
    </article>
  );
}

function StatsCard({ name, stats }: { name: string; stats: PlayerStats }) {
  return (
    <article className="prism-panel stats-card">
      <h3>{name}</h3>
      <dl className="profile-metrics">
        <div><dt>Место</dt><dd>{numbers.format(stats.place)}</dd></div>
        <div><dt>Часы</dt><dd>{numbers.format(stats.hours)}</dd></div>
        <div><dt>Смерти</dt><dd>{numbers.format(stats.deaths)}</dd></div>
        <div><dt>Очки</dt><dd>{numbers.format(stats.score)}</dd></div>
      </dl>
    </article>
  );
}
