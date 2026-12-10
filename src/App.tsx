import { useEffect, useRef, useState, type CSSProperties } from "react";
import {
  ArrowDown, ArrowDownToLine, ArrowLeft, ArrowRight, ArrowUpRight, Box,
  CalendarDays, Check, ChevronRight, CircleAlert, Gamepad2, Globe, Hexagon, Layers3,
  RefreshCw, Sparkles, WifiOff,
} from "lucide-react";
import { ExternalLink } from "./components/ExternalLink";
import { portalUrl, readCatalog, site, type Catalog, type Channel, type Release, type SeasonTheme } from "./portal";

import serverIcon from "./assets/server-icon.png";
import { usePackOperation, type PackSelection } from "./components/PackOperation";
import { PlayButton, PrismPage } from "./components/PrismPage";
import { boundInstances, usePrism, type Prism } from "./prism";

type Page = "overview" | "seasons" | "prism";
const pageLabels: Record<Page, string> = { overview: "Обзор", seasons: "Сезоны", prism: "Prism Launcher" };
type CatalogState =
  | { kind: "loading" }
  | { kind: "ready"; catalog: Catalog }
  | { kind: "error"; message: string };

const channelLabels = { regular: "Сезонный сервер", eternal: "Вечный сервер" };
const dateFormat = new Intl.DateTimeFormat("ru-RU", {
  day: "numeric", month: "short", year: "numeric", timeZone: "Europe/Moscow",
});

function formatDate(value: string) {
  const date = new Date(value);
  return Number.isNaN(date.valueOf()) ? "—" : dateFormat.format(date);
}

function formatSize(bytes: number) {
  const large = bytes >= 1024 ** 3;
  const size = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: large ? 2 : 1 })
    .format(bytes / (large ? 1024 ** 3 : 1024 ** 2));
  return `${size} ${large ? "ГБ" : "МБ"}`;
}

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

function SeasonIcon({ season, channel }: { season?: SeasonTheme; channel: Channel }) {
  const [failedUrl, setFailedUrl] = useState<string | null>(null);
  const icon = portalUrl(season?.iconUrl ?? null, "icon");
  const accent = /^#[0-9a-f]{6}$/i.test(season?.color1 ?? "") ? season?.color1 : undefined;
  return (
    <span className={`season-icon ${channel}`} style={{ "--season-color": accent } as CSSProperties} aria-hidden="true">
      {icon && failedUrl !== icon ? (
        <img src={icon} width="34" height="34" alt="" onError={() => setFailedUrl(icon)} />
      ) : season?.emoji || (channel === "regular" ? <Box size={22} /> : <Sparkles size={22} />)}
    </span>
  );
}

function ReleaseCard({ channel, release, season, onOpenError, prism, onPrepare, packBusy }: {
  channel: Channel;
  release: Release | null;
  season?: SeasonTheme;
  onOpenError: () => void;
  prism: Prism;
  onPrepare: (selection: PackSelection) => void;
  packBusy: boolean;
}) {
  const download = portalUrl(release?.downloadUrl ?? null, "download");
  const lite = portalUrl(release?.liteDownloadUrl ?? null, "download");
  const installed = boundInstances(prism, channel);
  return (
    <article className={`release-card ${channel}`}>
      <header className="release-head">
        <SeasonIcon season={season} channel={channel} />
        <div className="release-title">
          <p>{channelLabels[channel]}</p>
          <h3>{release?.title || season?.name || "Сборка"}</h3>
        </div>
        {release?.version && <span className="version">{release.version}</span>}
      </header>
      {release ? (
        <>
          <dl className="release-details">
            <div><dt>Размер архива</dt><dd>{formatSize(release.sizeBytes)}</dd></div>
            <div><dt>Опубликовано</dt><dd>{formatDate(release.publishedAt)}</dd></div>
          </dl>
          <div className="release-actions">
            {installed.map(({ binding, instance }) => (
              <PlayButton key={binding.variant} prism={prism} instance={instance} variant={binding.variant} />
            ))}
            {prism.native && release.manifestUrl && (
              <button type="button" className="button quiet" disabled={packBusy}
                onClick={() => onPrepare({ channel, variant: "standard", releaseId: release.id, title: release.title })}>
                {installed.some(({ binding }) => binding.variant === "standard") ? "Проверить сборку" : "Установить"}
              </button>
            )}
            {prism.native && release.liteManifestUrl && (
              <button type="button" className="button quiet" disabled={packBusy}
                onClick={() => onPrepare({ channel, variant: "lite", releaseId: release.id, title: release.title })}>
                {installed.some(({ binding }) => binding.variant === "lite") ? "Проверить Lite" : "Установить Lite"}
              </button>
            )}
            {download && (
              <ExternalLink href={download} className="button download" onErrorOpening={onOpenError}>
                <ArrowDownToLine size={17} /> Скачать архив
              </ExternalLink>
            )}
            {lite && (
              <ExternalLink href={lite} className="button quiet" onErrorOpening={onOpenError}
                aria-label={`Скачать Lite — ${release.title}`}>
                Lite <ArrowUpRight size={14} />
              </ExternalLink>
            )}
          </div>
        </>
      ) : <p className="empty">Сборка ещё не опубликована.</p>}
    </article>
  );
}

export function App() {
  const [page, setPage] = useState<Page>("overview");
  const prism = usePrism(page !== "seasons");
  const packs = usePackOperation(() => void prism.refresh());
  const [state, setState] = useState<CatalogState>({ kind: "loading" });
  const [reload, setReload] = useState(0);
  const [openError, setOpenError] = useState(false);
  const releasesRef = useRef<HTMLElement>(null);

  useEffect(() => {
    let active = true;
    void readCatalog().then(
      (catalog) => { if (active) setState({ kind: "ready", catalog }); },
      (error: unknown) => { if (active) setState({ kind: "error", message: describeError(error) }); },
    );
    return () => { active = false; };
  }, [reload]);

  function refresh() {
    setOpenError(false);
    setState({ kind: "loading" });
    setReload((count) => count + 1);
  }

  const catalog = state.kind === "ready" ? state.catalog : undefined;
  const activeSeason = catalog?.seasons.seasons.find((season) => season.id === catalog.seasons.currentId);
  const regularRelease = catalog?.releases.regular;
  const releaseSeason = catalog?.seasons.seasons.find((season) => season.id === regularRelease?.seasonId);
  const showOpenError = () => setOpenError(true);

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <Brand />
        <nav className="nav" aria-label="Разделы лаунчера">
          <button type="button" aria-current={page === "overview" ? "page" : undefined} onClick={() => setPage("overview")}>
            <Layers3 size={18} /><span>Обзор</span><ChevronRight size={16} className="nav-chevron" />
          </button>
          <button type="button" aria-current={page === "seasons" ? "page" : undefined} onClick={() => setPage("seasons")}>
            <CalendarDays size={18} /><span>Сезоны</span><ChevronRight size={16} className="nav-chevron" />
          </button>
          <button type="button" aria-current={page === "prism" ? "page" : undefined} onClick={() => setPage("prism")}>
            <Gamepad2 size={18} /><span>Prism Launcher</span><ChevronRight size={16} className="nav-chevron" />
          </button>
        </nav>
        <div className="sidebar-footer">
          <ExternalLink href={site + "/"} className="site-link" onErrorOpening={showOpenError}>
            <Globe size={17} /><span>Сайт сервера</span><ArrowUpRight size={15} />
          </ExternalLink>
          <div className="edition"><Hexagon size={13} /><span>Версия {__APP_VERSION__}</span></div>
        </div>
      </aside>

      <main className="content">
        <header className="topbar">
          <span>{pageLabels[page]}</span>
          {page !== "prism" && <div className="topbar-actions">
            {state.kind === "ready" && <span className="online"><Check size={14} /> Каталог загружен</span>}
            <button type="button" className="button refresh" disabled={state.kind === "loading"} onClick={refresh}>
              <RefreshCw size={15} className={state.kind === "loading" ? "spinning" : ""} />
              <span>{state.kind === "loading" ? "Загрузка…" : "Обновить"}</span>
            </button>
          </div>}
        </header>

        {packs.panel}
        {prism.error && <p className="banner" role="alert"><CircleAlert size={18} /> {prism.error}</p>}
        {openError && <p className="banner" role="alert"><CircleAlert size={18} /> Не удалось открыть системный браузер.</p>}

        {page === "overview" ? (
          <>
            <section className="hero" aria-labelledby="hero-title">
              <div className="hero-copy">
                {activeSeason && <span className="hero-season"><i /> {activeSeason.name}</span>}
                <h1 id="hero-title">Bumble<br /><em>Shield</em></h1>
                <p>Minecraft Java Edition</p>
                <button type="button" className="button hero-button" onClick={() => {
                  releasesRef.current?.focus({ preventScroll: true });
                  releasesRef.current?.scrollIntoView({ block: "nearest" });
                }}>
                  К сборкам <ArrowDown size={16} />
                </button>
              </div>
            </section>

            <section className="section" ref={releasesRef} tabIndex={-1} aria-labelledby="releases-heading">
              <header className="section-head">
                <div><h2 id="releases-heading">Сборки</h2><p>Последние выпуски на сайте сервера</p></div>
                {catalog && <button type="button" className="text-button" onClick={() => setPage("seasons")}>
                  Все сезоны <ArrowRight size={16} />
                </button>}
              </header>

              {catalog ? (
                <div className="release-grid">
                  <ReleaseCard channel="regular" release={catalog.releases.regular} season={releaseSeason} onOpenError={showOpenError} prism={prism} onPrepare={packs.prepare} packBusy={packs.busy} />
                  <ReleaseCard channel="eternal" release={catalog.releases.eternal} season={catalog.seasons.eternal} onOpenError={showOpenError} prism={prism} onPrepare={packs.prepare} packBusy={packs.busy} />
                </div>
              ) : (
                <>
                  <CatalogNotice state={state} retry={refresh} />
                  {(["regular", "eternal"] as const).flatMap((channel) => boundInstances(prism, channel)).map(({ binding, instance }) => (
                    <div key={instance.path} className="offline-instance">
                      <span>{instance.name}</span>
                      <PlayButton prism={prism} instance={instance} variant={binding.variant} />
                    </div>
                  ))}
                </>
              )}
            </section>
          </>
        ) : page === "prism" ? (
          <PrismPage prism={prism} catalog={catalog} onOpenError={showOpenError} onRollback={packs.rollback} packBusy={packs.busy} />
        ) : (
          <section className="section seasons-page" aria-labelledby="seasons-heading">
            <button type="button" className="text-button back" onClick={() => setPage("overview")}>
              <ArrowLeft size={16} /> К обзору
            </button>
            <header className="section-head"><div><h1 id="seasons-heading">Сезоны</h1></div></header>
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
