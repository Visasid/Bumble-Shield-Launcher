import { useState, type CSSProperties } from "react";
import { ArrowDownToLine, ArrowRight, Box, FolderOpen, RefreshCw, RotateCcw, Sparkles } from "lucide-react";
import { portalUrl, type Catalog, type Channel, type Release, type SeasonTheme } from "../portal";
import { boundInstances, type Prism, type Variant } from "../prism";
import { ExternalLink } from "./ExternalLink";
import { formatBytes, type PackSelection } from "./PackOperation";
import { PlayButton } from "./PrismPage";

export const channels = ["regular", "eternal"] as const;
export const channelLabels = { regular: "Сезонный сервер", eternal: "Вечный сервер" };

const dateFormat = new Intl.DateTimeFormat("ru-RU", {
  day: "numeric", month: "short", year: "numeric", timeZone: "Europe/Moscow",
});

export function formatDate(value: string) {
  const date = new Date(value);
  return Number.isNaN(date.valueOf()) ? "—" : dateFormat.format(date);
}

function safeColor(value?: string) {
  return value && /^#[0-9a-f]{6}$/i.test(value) ? value : undefined;
}

export function SeasonIcon({ season, channel }: { season?: SeasonTheme; channel: Channel }) {
  const [failedUrl, setFailedUrl] = useState<string | null>(null);
  const [loadedUrl, setLoadedUrl] = useState<string | null>(null);
  const icon = portalUrl(season?.iconUrl ?? null, "icon");
  const showIcon = icon !== null && loadedUrl === icon && failedUrl !== icon;
  const colors = {
    "--season-start": safeColor(season?.color1),
    "--season-end": safeColor(season?.color2),
  } as CSSProperties;
  return (
    <span className={`season-icon ${channel}`} style={colors} aria-hidden="true">
      {!showIcon && (season?.emoji || (channel === "regular" ? <Box size={22} /> : <Sparkles size={22} />))}
      {icon && failedUrl !== icon && (
        <img src={icon} width="32" height="32" alt="" className={showIcon ? undefined : "icon-loading"}
          onLoad={() => setLoadedUrl(icon)} onError={() => setFailedUrl(icon)} />
      )}
    </span>
  );
}

function releaseTheme(catalog: Catalog | undefined, channel: Channel) {
  if (channel === "eternal") return catalog?.seasons.eternal;
  return catalog?.seasons.seasons.find((season) => season.id === catalog.releases.regular?.seasonId);
}

export function ReleaseOverview({ offline, catalog, prism, onManage }: {
  offline: boolean;
  catalog?: Catalog;
  prism: Prism;
  onManage: (channel: Channel) => void;
}) {
  return (
    <div className="release-grid">
      {channels.map((channel) => {
        const release = catalog?.releases[channel];
        const installed = boundInstances(prism, channel);
        if (!catalog && !installed.length) return null;
        return (
          <article className="release-card" key={channel}>
            <header className="release-head">
              <SeasonIcon season={releaseTheme(catalog, channel)} channel={channel} />
              <div className="release-title">
                <p>{channelLabels[channel]}</p>
                <h3>{release?.title ?? installed[0]?.instance.name ?? "Сборка"}</h3>
              </div>
              {!offline && release?.version && <span className="version">{release.version}</span>}
            </header>
            {offline && installed.length > 0 && <p className="prism-note">
              {installed.map(({ binding }) => `${binding.variant === "lite" ? "Lite" : "Основная"} · выпуск ${binding.releaseId}`).join(" / ")}
            </p>}
            {catalog && !release && <p className="empty">Сборка ещё не опубликована.</p>}
            {(release || installed.length > 0) && (
              <div className="release-actions">
                {installed.map(({ instance, binding }) => <PlayButton key={binding.variant} prism={prism} instance={instance} variant={binding.variant} />)}
                <button type="button" className="button quiet" onClick={() => onManage(channel)}>
                  Подробнее<span className="visually-hidden"> · {channelLabels[channel]}</span> <ArrowRight size={15} />
                </button>
              </div>
            )}
          </article>
        );
      })}
    </div>
  );
}

export function PackCatalog({ offline, catalog, channel, onChannel, prism, onPrism, onOpenError, onPrepare, onRollback, busy }: {
  offline: boolean;
  catalog?: Catalog;
  channel: Channel;
  onChannel: (channel: Channel) => void;
  prism: Prism;
  onPrism: () => void;
  onOpenError: () => void;
  onPrepare: (selection: PackSelection) => void;
  onRollback: (channel: Channel, variant: Variant) => void;
  busy: boolean;
}) {
  const release = catalog?.releases[channel];
  const installed = boundInstances(prism, channel);
  const variants = (["standard", "lite"] as const).filter((variant) => (
    (variant === "standard" ? release : release?.liteManifestUrl || release?.liteDownloadUrl) ||
    installed.some(({ binding }) => binding.variant === variant)
  ));
  const installation = prism.data?.installation;
  return (
    <section className="section manager-page" aria-labelledby="page-title">
      <header className="section-head page-heading"><h1 id="page-title" tabIndex={-1}>Сборки</h1></header>
      <fieldset className="channel-selector">
        <legend className="visually-hidden">Сервер</legend>
        {channels.map((option) => (
          <label key={option}>
            <input className="visually-hidden" type="radio" name="channel" value={option}
              checked={option === channel} onChange={() => onChannel(option)} />
            <span><SeasonIcon season={releaseTheme(catalog, option)} channel={option} />{channelLabels[option]}</span>
          </label>
        ))}
      </fieldset>
      {!prism.native && <p className="notice manager-notice">Установка сборок и запуск игры доступны в настольном приложении.</p>}
      {prism.data && !installation && (
        <div className="notice manager-notice">
          <span>Подключите Prism Launcher, чтобы устанавливать сборки и запускать игру.</span>
          <button type="button" className="button quiet" onClick={onPrism}>Настроить Prism <ArrowRight size={15} /></button>
        </div>
      )}
      {release && (
        <header className="manager-release">
          <div><p>Выпуск {release.id}</p><h2>{release.title}</h2></div>
          <dl><div><dt>Версия</dt><dd>{release.version ?? `№ ${release.id}`}</dd></div>
            <div><dt>Дата выпуска</dt><dd>{formatDate(release.publishedAt)}</dd></div></dl>
        </header>
      )}
      {catalog && !release && <p className="notice manager-notice">Сборка ещё не опубликована.</p>}
      {offline && !variants.length && <p className="notice">Для этого сервера нет локальных сборок. Выберите другой сервер или откройте Prism Launcher.</p>}
      <div className="pack-list">
        {variants.map((variant) => {
          const local = installed.find(({ binding }) => binding.variant === variant);
          const rollback = prism.data?.rollback.find((binding) => binding.channel === channel && binding.variant === variant &&
            binding.dataDir === installation?.dataDir && prism.data?.instances.some((instance) => instance.path === binding.instancePath && instance.launchable));
          return <PackVariant key={variant} {...{ channel, variant, release: offline ? undefined : release, prism, local, rollback, busy, onPrepare, onRollback, onOpenError }} />;
        })}
      </div>
    </section>
  );
}

function PackVariant({ channel, variant, release, prism, local, rollback, busy, onPrepare, onRollback, onOpenError }: {
  channel: Channel;
  variant: Variant;
  release?: Release | null;
  prism: Prism;
  local?: ReturnType<typeof boundInstances>[number];
  rollback?: NonNullable<Prism["data"]>["rollback"][number];
  busy: boolean;
  onPrepare: (selection: PackSelection) => void;
  onRollback: (channel: Channel, variant: Variant) => void;
  onOpenError: () => void;
}) {
  const standard = variant === "standard";
  const title = standard ? "Основная версия" : "Lite";
  const archive = portalUrl((standard ? release?.downloadUrl : release?.liteDownloadUrl) ?? null, "download");
  const manifest = standard ? release?.manifestUrl : release?.liteManifestUrl;
  const newer = Boolean(local && release && local.binding.releaseId < release.id);
  const action = newer ? "Рассчитать обновление" : local ? "Проверить файлы" : "Установить";
  return (
    <article className="release-card pack-variant">
      <header className="section-head">
        <h3>{title}</h3>
        {prism.native && prism.data && <span className={`version${newer ? " available" : ""}`}>
          {newer ? "Доступно обновление" : local ? "Установлена" : "Нет привязки"}
        </span>}
      </header>
      {!release && !local && <p className="prism-note">Для установки нужна связь с сайтом.</p>}
      {local && (
        <dl className="release-details">
          <div><dt>Экземпляр Prism</dt><dd>{local.instance.name}</dd></div>
          <div><dt>Установленный выпуск</dt><dd>{local.binding.releaseId}{newer && release ? ` → ${release.id}` : ""}</dd></div>
        </dl>
      )}
      <div className="release-actions">
        {local && <PlayButton prism={prism} instance={local.instance} variant={variant} />}
        {prism.native && release && manifest && (
          <button type="button" className={`button ${local ? "quiet" : "play"}`} disabled={busy || !prism.data?.installation}
            onClick={() => onPrepare({ channel, variant, releaseId: release.id, title: release.title })}>
            <RefreshCw size={15} /> {action}<span className="visually-hidden"> · {title}</span>
          </button>
        )}
        {local && <button type="button" className="button quiet" disabled={prism.busy}
          onClick={() => void prism.refresh({ kind: "open_folder", instancePath: local.instance.path })}>
          <FolderOpen size={15} /> Папка экземпляра<span className="visually-hidden"> · {title}</span>
        </button>}
        {archive && <ExternalLink href={archive} className="button download" onErrorOpening={onOpenError}>
          <ArrowDownToLine size={15} /> Скачать ZIP{standard && release ? ` · ${formatBytes(release.sizeBytes)}` : ""}<span className="visually-hidden"> · {title}</span>
        </ExternalLink>}
      </div>
      {rollback && <div className="instance-binding pack-rollback">
        <span>Предыдущий экземпляр · выпуск {rollback.releaseId}</span>
        <button type="button" className="text-button" disabled={busy} onClick={() => onRollback(channel, variant)}>
          <RotateCcw size={14} /> Вернуть привязку<span className="visually-hidden"> · {title}</span>
        </button>
      </div>}
    </article>
  );
}
