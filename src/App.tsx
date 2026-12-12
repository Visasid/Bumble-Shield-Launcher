import { useEffect, useRef, useState } from "react";
import {
  ArrowRight, ArrowUpRight, BarChart3, Box, CalendarDays, Check, CircleAlert,
  Gamepad2, Globe, Hexagon, House, RefreshCw, Settings, UserRound, WifiOff,
} from "lucide-react";
import { AccountPage, useAccount } from "./components/AccountPage";
import { MySeason, MySeasonSignIn } from "./components/MySeason";
import { ExternalLink } from "./components/ExternalLink";
import { PackCatalog, ReleaseOverview, SeasonIcon, formatDate } from "./components/PackCatalog";
import { usePackOperation } from "./components/PackOperation";
import { PrismPage } from "./components/PrismPage";
import { Notifications } from "./components/Notifications";
import { SettingsPage } from "./components/SettingsPage";
import { StatisticsPage } from "./components/StatisticsPage";
import { readCatalog, site, type Catalog, type Channel, type SeasonTheme } from "./portal";
import { boundInstances, usePrism } from "./prism";

import serverIcon from "./assets/server-icon.png";

const navigation = [
  { page: "overview", label: "Главная", Icon: House },
  { page: "packs", label: "Сборки", Icon: Box },
  { page: "statistics", label: "Статистика", Icon: BarChart3 },
  { page: "seasons", label: "Сезоны", Icon: CalendarDays },
  { page: "account", label: "Аккаунт", Icon: UserRound },
  { page: "prism", label: "Prism Launcher", Icon: Gamepad2 },
  { page: "settings", label: "Настройки", Icon: Settings },
] as const;
type Page = (typeof navigation)[number]["page"];

type CatalogState =
  | { kind: "loading" }
  | { kind: "ready"; catalog: Catalog }
  | { kind: "error"; message: string };

function describeError(error: unknown) {
  if (error === "invalid_response" || error instanceof SyntaxError) {
    return "Сайт вернул данные в неожиданном формате.";
  }
  if (typeof error === "object" && error !== null && "status" in error) {
    return `Сайт вернул ошибку HTTP ${String(error.status)}.`;
  }
  return "Проверьте подключение к интернету и попробуйте ещё раз.";
}

function Brand() {
  return (
    <div className="brand">
      <img className="brand-mark" src={serverIcon} width="40" height="40" alt="" />
      <span><strong>Bumble Shield</strong><small>Launcher</small></span>
    </div>
  );
}

export function App({ background }: { background?: string }) {
  const [showAlerts, setShowAlerts] = useState(false);
  const [page, setPage] = useState<Page>("overview");
  const prism = usePrism(true);
  const account = useAccount();
  const [profileNick, setProfileNick] = useState<string>();
  const [rankingSeason, setRankingSeason] = useState<string>();
  const packs = usePackOperation(() => void prism.refresh());
  const [state, setState] = useState<CatalogState>({ kind: "loading" });
  const [reload, setReload] = useState(0);
  const [openError, setOpenError] = useState(false);
  const [channel, setChannel] = useState<Channel>("regular");
  const contentRef = useRef<HTMLElement>(null);
  const focusOnNavigation = useRef(false);

  useEffect(() => {
    if (!focusOnNavigation.current) return;
    focusOnNavigation.current = false;
    window.scrollTo({ top: 0, behavior: "instant" });
    contentRef.current?.querySelector("h1")?.focus({ preventScroll: true });
  }, [page]);

  function navigate(next: Page) {
    if (next === page) return;
    setShowAlerts(false);
    if (next !== "statistics") {
      setProfileNick(undefined);
      setRankingSeason(undefined);
    }
    focusOnNavigation.current = true;
    setPage(next);
  }

  function manage(next: Channel) {
    setChannel(next);
    navigate("packs");
  }

  useEffect(() => {
    let active = true;
    void readCatalog().then(
      (catalog) => { if (active) setState({ kind: "ready", catalog }); },
      (error: unknown) => { if (active) setState({ kind: "error", message: describeError(error) }); },
    );
    return () => { active = false; };
  }, [reload]);

  function openStatistics(nick?: string, seasonId?: string) {
    setProfileNick(nick);
    setRankingSeason(seasonId);
    navigate("statistics");
  }

  function refresh() {
    setOpenError(false);
    setState({ kind: "loading" });
    setReload((count) => count + 1);
  }

  const catalog = state.kind === "ready" ? state.catalog : undefined;
  const activeSeason = catalog?.seasons.seasons.find((season) => season.id === catalog.seasons.currentId);
  const personalSeason = activeSeason ?? catalog?.seasons.eternal;
  const hasLocal = boundInstances(prism, "regular").length > 0 || boundInstances(prism, "eternal").length > 0;
  const showOpenError = () => setOpenError(true);

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <Brand />
        <nav className="nav" aria-label="Разделы лаунчера">
          {navigation.map(({ page: destination, label, Icon }) => (
            <button key={destination} type="button" title={label}
              aria-current={page === destination ? "page" : undefined} onClick={() => navigate(destination)}>
              <Icon size={18} /><span>{label}</span>
            </button>
          ))}
        </nav>
        <div className="sidebar-footer">
          <ExternalLink href={site + "/"} className="site-link" onErrorOpening={showOpenError}>
            <Globe size={17} /><span>Сайт сервера</span><ArrowUpRight size={15} />
          </ExternalLink>
          {prism.data && <button type="button" className="prism-connection" onClick={() => navigate("prism")}>
            <span className={prism.data.installation ? "connected" : undefined} aria-hidden="true" />
            <span>{prism.data.installation ? "Prism подключён" : "Подключить Prism"}</span>
          </button>}
          <div className="edition"><Hexagon size={13} /><span>Версия {__APP_VERSION__}</span></div>
        </div>
      </aside>

      <main className="content" ref={contentRef}>
        <header className="topbar">
          <span>{navigation.find((item) => item.page === page)?.label}</span>
          <div className="topbar-actions">
          {page !== "settings" && page !== "prism" && page !== "statistics" && page !== "account" && <>
            {state.kind === "ready" && <span className="online"><Check size={14} /> Каталог загружен</span>}
            <button type="button" className="button refresh" disabled={state.kind === "loading"} onClick={refresh}>
              <RefreshCw size={15} className={state.kind === "loading" ? "spinning" : ""} />
              <span>{state.kind === "loading" ? "Загрузка…" : "Обновить"}</span>
            </button>
          </>}
          <Notifications onPacks={() => { refresh(); navigate("packs"); }}
            onSettings={() => { navigate("settings"); setShowAlerts(true); document.getElementById("alerts")?.scrollIntoView(); }} />
          </div>
        </header>

        {packs.panel}
        {prism.error && <p className="banner" role="alert"><CircleAlert size={18} /> {prism.error}</p>}
        {openError && <p className="banner" role="alert"><CircleAlert size={18} /> Не удалось открыть системный браузер.</p>}

        {page === "overview" ? (
          <>
            <section className="hero" aria-labelledby="hero-title">
              {background && <img className="site-hero-background" src={background} alt="" aria-hidden="true"
                />}
              <div className="hero-copy">
                <p className="hero-platform">Minecraft Java Edition</p>
                <h1 id="hero-title" tabIndex={-1}>Bumble <em>Shield</em></h1>
                {activeSeason && <button type="button" className="hero-season" onClick={() => navigate("seasons")}>
                  <SeasonIcon season={activeSeason} channel="regular" /> Текущий сезон · {activeSeason.name}
                </button>}
                <div className="hero-actions">
                  <button type="button" className="button play" onClick={() => navigate("packs")}>
                    <Box size={18} /> Открыть сборки <ArrowRight size={16} />
                  </button>
                </div>
              </div>
            </section>
            {account.profile && personalSeason ? (
              <MySeason key={`${account.profile.id}:${account.profile.nick}:${personalSeason.id}`}
                account={account.profile} season={personalSeason}
                onProfile={() => openStatistics(account.profile?.nick, personalSeason.id)}
                onRanking={() => openStatistics(undefined, personalSeason.id)} />
            ) : account.native && account.profile === null && (
              <MySeasonSignIn onAccount={() => navigate("account")} />
            )}
            <section className="section" aria-labelledby="releases-heading">
              <header className="section-head">
                <h2 id="releases-heading">Серверы</h2>
                <button type="button" className="text-button" onClick={() => navigate("seasons")}>
                  Все сезоны <ArrowRight size={16} />
                </button>
              </header>
              {!catalog && <CatalogNotice state={state} retry={refresh} />}
              {(catalog || hasLocal) && <ReleaseOverview catalog={catalog} prism={prism} onManage={manage} />}
            </section>
          </>
        ) : page === "packs" ? (
          <>
            {!catalog && <CatalogNotice state={state} retry={refresh} />}
            <PackCatalog catalog={catalog} channel={channel} onChannel={setChannel} prism={prism} onPrism={() => navigate("prism")}
              onOpenError={showOpenError} onPrepare={packs.prepare} onRollback={packs.rollback} busy={packs.busy} />
          </>
        ) : page === "statistics" ? (
          <StatisticsPage seasons={catalog?.seasons} initialNick={profileNick} initialSeason={rankingSeason} ownNick={account.profile?.nick} />
        ) : page === "account" ? (
          <AccountPage account={account} onProfile={openStatistics} />
        ) : page === "settings" ? (
          <SettingsPage showAlerts={showAlerts} />
        ) : page === "prism" ? (
          <PrismPage prism={prism} catalog={catalog} onOpenError={showOpenError} onRollback={packs.rollback} packBusy={packs.busy} />
        ) : (
          <section className="section seasons-page" aria-labelledby="seasons-heading">
            <header className="section-head page-heading"><h1 id="seasons-heading" tabIndex={-1}>Сезоны</h1></header>
            {catalog ? (
              <div className="season-list">
                <SeasonRow season={catalog.seasons.eternal} channel="eternal" label="Вечный сервер" />
                {catalog.seasons.seasons.map((season) => (
                  <SeasonRow key={season.id} season={season} channel="regular"
                    label={season.id === catalog.seasons.currentId ? "Текущий сезон" : undefined}
                    dates={season.ends
                      ? `${formatDate(season.starts)} — ${formatDate(season.ends)}`
                      : `С ${formatDate(season.starts)}`}
                  />
                ))}
              </div>
            ) : <CatalogNotice state={state} retry={refresh} />}
          </section>
        )}
      </main>
    </div>
  );
}

function CatalogNotice({ state, retry }: { state: CatalogState; retry: () => void }) {
  if (state.kind === "ready") return null;
  if (state.kind === "loading") return <p className="notice" role="status">Загружаем каталог Bumble Shield…</p>;
  return (
    <div className="notice" role="alert">
      <WifiOff size={23} />
      <div><strong>Каталог недоступен</strong><p>{state.message}</p></div>
      <button type="button" className="button quiet" onClick={retry}>Повторить</button>
    </div>
  );
}

function SeasonRow({ season, channel, label, dates }: {
  season: SeasonTheme;
  channel: Channel;
  label?: string;
  dates?: string;
}) {
  return (
    <article className="season-row">
      <SeasonIcon season={season} channel={channel} />
      <div><h2>{season.name}</h2>{dates && <p>{dates}</p>}
        {season.description && <p className="season-description">{season.description}</p>}
      </div>
      {label && <span className="version">{label}</span>}
    </article>
  );
}
