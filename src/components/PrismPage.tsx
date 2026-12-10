import { useState } from "react";
import { ArrowUpRight, CircleAlert, FolderOpen, Gamepad2, Play, RefreshCw } from "lucide-react";
import type { Catalog, Channel } from "../portal";
import { gameLabels, prismUrl, type Binding, type Instance, type Prism, type Variant } from "../prism";
import { ExternalLink } from "./ExternalLink";

const loaders: Record<string, string> = {
  "net.minecraftforge": "Forge",
  "net.neoforged": "NeoForge",
  "net.fabricmc.fabric-loader": "Fabric",
  "org.quiltmc.quilt-loader": "Quilt",
  "com.mumfrey.liteloader": "LiteLoader",
};

type Choice = Pick<Binding, "channel" | "variant" | "releaseId"> & { label: string };
const channelLabels: Record<Channel, string> = { regular: "Сезонная", eternal: "Вечная" };

export function PlayButton({ prism, instance, variant }: { prism: Prism; instance: Instance; variant?: Variant }) {
  const launching = instance.gameState === "launch_requested";
  const running = instance.gameState === "running";
  const label = launching ? "Запускается…" : running ? "Игра запущена" : variant === "lite" ? "Играть в Lite" : "Играть";
  return (
    <button type="button" className="button play" disabled={prism.busy || !instance.launchable || launching || running}
      onClick={() => void prism.refresh({ kind: "launch", instancePath: instance.path })}>
      <Play size={16} /> {label}
    </button>
  );
}

export function PrismPage({ prism, catalog, onOpenError, onRollback, packBusy }: {
  prism: Prism;
  catalog?: Catalog;
  onOpenError: () => void;
  onRollback: (channel: Channel, variant: Variant) => void;
  packBusy: boolean;
}) {
  const { data, busy, native, refresh } = prism;
  if (!native) {
    return <section className="section prism-page"><h1 tabIndex={-1}>Prism Launcher</h1><p className="notice">Управление экземплярами доступно в настольном приложении.</p></section>;
  }

  const choices: Choice[] = (["regular", "eternal"] as const).flatMap((channel) => {
    const release = catalog?.releases[channel];
    if (!release) return [];
    const label = [release.title, release.version].filter(Boolean).join(" ");
    const standard: Choice = { channel, variant: "standard", releaseId: release.id, label };
    return release.liteDownloadUrl
      ? [standard, { ...standard, variant: "lite" as const, label: label + " Lite" }]
      : [standard];
  });
  const profile = data?.installation;
  const hasOverride = data && Object.values(data.overrides).some(Boolean);

  return (
    <section className="section prism-page" aria-labelledby="prism-heading">
      <header className="section-head">
        <div><h1 id="prism-heading" tabIndex={-1}>Prism Launcher</h1><p>Установленные экземпляры Minecraft</p></div>
        <button type="button" className="button refresh" onClick={() => void refresh()} disabled={busy}><RefreshCw size={15} /> Обновить список</button>
      </header>
      {!data && !prism.error && <p className="notice" role="status">Ищем Prism Launcher…</p>}
      {data && (
        <div className="prism-panel">
          {profile ? (
            <>
              <h2>Подключение</h2>
              <p className="prism-path" title={profile.executable}>{profile.flatpak ? "Prism Launcher · Flatpak" : profile.executable}</p>
              <p className="prism-path" title={profile.dataDir}>Данные · {profile.dataDir}</p>
              <div className="prism-actions">
                <button type="button" className="button quiet" disabled={busy} onClick={() => void refresh({ kind: "open_prism" })}>
                  <ArrowUpRight size={16} /> Открыть Prism
                </button>
                <button type="button" className="button quiet" disabled={busy} onClick={() => void refresh({ kind: "import_zip" })}>
                  <FolderOpen size={16} /> Импортировать ZIP
                </button>
              </div>
              <p className="prism-note">Подтвердите импорт в Prism и обновите список экземпляров.</p>
            </>
          ) : (
            <>
              <h2>Prism Launcher не найден</h2>
              <p className="prism-note">Установите Prism Launcher или укажите путь к уже установленному приложению.</p>
              <ExternalLink className="button download" href={prismUrl} onErrorOpening={onOpenError}>Скачать Prism Launcher <ArrowUpRight size={15} /></ExternalLink>
            </>
          )}
          <details className="prism-settings">
            <summary>Пути Prism Launcher</summary>
            <div className="prism-actions">
              <button type="button" className="button quiet" disabled={busy} onClick={() => void refresh({ kind: "choose", location: "executable" })}>Выбрать приложение</button>
              <button type="button" className="button quiet" disabled={busy} onClick={() => void refresh({ kind: "choose", location: "data_dir" })}>Папка данных</button>
              <button type="button" className="button quiet" disabled={busy} onClick={() => void refresh({ kind: "choose", location: "instances_dir" })}>Папка экземпляров</button>
              {hasOverride && (
                <button type="button" className="text-button" disabled={busy} onClick={() => void refresh({ kind: "reset_locations" })}>Автоопределение</button>
              )}
            </div>
            {data.overrides.instancesDir && <p className="prism-path">Экземпляры · {data.overrides.instancesDir}</p>}
          </details>
        </div>
      )}
      {data?.scanFailed && <p className="banner" role="alert"><CircleAlert size={18} /> Не удалось прочитать папки экземпляров. Проверьте пути в Prism.</p>}
      {profile && data && (
        <div className="prism-instances">
          {!data.scanFailed && data.instances.length === 0 && <p className="notice">Экземпляров пока нет. Создайте или импортируйте экземпляр в Prism Launcher.</p>}
          {data.instances.map((instance) => (
            <InstanceRow key={instance.path} instance={instance} prism={prism} choices={choices}
              binding={data.bindings.find((binding) => binding.instancePath === instance.path && binding.dataDir === profile.dataDir)} />
          ))}
        </div>
      )}
      {data?.rollback.filter((binding) => binding.dataDir === profile?.dataDir
        && data.instances.some((instance) => instance.path === binding.instancePath && instance.launchable)).map((binding) => (
        <div key={`${binding.channel}:${binding.variant}`} className="instance-binding">
          <span>{channelLabels[binding.channel]} сборка{binding.variant === "lite" ? " · Lite" : ""} · предыдущий экземпляр, выпуск {binding.releaseId}</span>
          <button type="button" className="button quiet" disabled={packBusy}
            onClick={() => onRollback(binding.channel, binding.variant)}>Вернуть привязку</button>
        </div>
      ))}
      {data?.bindings.some(({ instancePath, dataDir }) => dataDir !== profile?.dataDir || !data.instances.some((instance) => instance.path === instancePath)) && (
        <p className="prism-note">Часть привязок относится к экземплярам вне текущего списка.</p>
      )}
    </section>
  );
}

function InstanceRow({ instance, prism, binding, choices }: {
  instance: Instance;
  prism: Prism;
  binding?: Binding;
  choices: Choice[];
}) {
  const [selected, setSelected] = useState("");
  const choice = choices.find((item) => `${item.channel}:${item.variant}:${item.releaseId}` === selected);
  const { busy, refresh } = prism;
  return (
    <article className="prism-panel instance-row">
      <div className="instance-head">
        <span className="season-icon" aria-hidden="true"><Gamepad2 size={22} /></span>
        <div>
          <h2>{instance.name}</h2>
          <p className="prism-note">{[
            instance.minecraft ? `Minecraft ${instance.minecraft}` : "Версия Minecraft неизвестна",
            ...instance.loaders.map(({ uid, version }) => `${loaders[uid] ?? uid} ${version}`),
            gameLabels[instance.gameState],
          ].join(" · ")}</p>
        </div>
      </div>
      <div className="prism-actions">
        {instance.launchable && <PlayButton prism={prism} instance={instance} />}
        <button type="button" className="button quiet" disabled={busy}
          onClick={() => void refresh({ kind: "open_folder", instancePath: instance.path })}>
          <FolderOpen size={16} /> Открыть папку
        </button>
      </div>
      {!instance.launchable && <p className="prism-note">Запуск недоступен. Проверьте метаданные, папку экземпляра в Prism и отсутствие дубликатов его ID.</p>}
      {binding && <div className="instance-binding">
        <span>{channelLabels[binding.channel]} сборка{binding.variant === "lite" ? " · Lite" : ""} · выпуск {binding.releaseId}</span>
        <button type="button" className="text-button" disabled={busy}
          onClick={() => void refresh({ kind: "unbind", channel: binding.channel, variant: binding.variant })}>Отвязать</button>
      </div>}
      {instance.launchable && choices.length > 0 && (
        <form className="instance-binding" onSubmit={(event) => {
          event.preventDefault();
          if (choice) void refresh({ kind: "bind", instancePath: instance.path, channel: choice.channel, variant: choice.variant, releaseId: choice.releaseId });
        }}>
          <select aria-label={`Сборка для ${instance.name}`} value={selected} onChange={(event) => setSelected(event.target.value)}>
            <option value="">Выберите установленную сборку</option>
            {choices.map(({ channel, variant, releaseId, label }) => <option key={`${channel}:${variant}:${releaseId}`} value={`${channel}:${variant}:${releaseId}`}>{label}</option>)}
          </select>
          <button type="submit" className="button quiet" disabled={!choice || busy}>{binding ? "Изменить привязку" : "Привязать"}</button>
        </form>
      )}
    </article>
  );
}
