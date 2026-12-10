import { invoke, isTauri } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import type { Channel } from "./portal";

export const prismUrl = "https://prismlauncher.org/download/";
export type Variant = "standard" | "lite";
export type GameState = "launch_requested" | "running" | "not_observed" | "unknown";

export const gameLabels: Record<GameState, string> = {
  launch_requested: "Запуск запрошен",
  running: "Игра запущена",
  not_observed: "Игра не обнаружена",
  unknown: "Состояние неизвестно",
};

export interface Instance {
  id: string;
  path: string;
  name: string;
  minecraft: string | null;
  loaders: { uid: string; version: string }[];
  launchable: boolean;
  gameState: GameState;
}

export interface Binding {
  channel: Channel;
  variant: Variant;
  releaseId: number;
  managedRelease?: { packId: string; sequence: number; manifestHash: string } | null;
  dataDir: string;
  instancePath: string;
}

type Location = "executable" | "data_dir" | "instances_dir";
type Locations = { executable: string | null; dataDir: string | null; instancesDir: string | null };

interface Snapshot {
  installation: { executable: string; dataDir: string; flatpak: boolean } | null;
  instances: Instance[];
  bindings: Binding[];
  rollback: Binding[];
  overrides: Locations;
  scanFailed: boolean;
}

type Action =
  | { kind: "choose"; location: Location }
  | { kind: "reset_locations" | "open_prism" | "import_zip" }
  | { kind: "launch" | "open_folder"; instancePath: string }
  | { kind: "bind"; instancePath: string; channel: Channel; variant: Variant; releaseId: number }
  | { kind: "unbind"; channel: Channel; variant: Variant };

const errorMessages: Record<string, string> = {
  storage: "Не удалось прочитать или сохранить настройки Prism.",
  invalid_path: "Выбранный файл или папка недоступны. Проверьте путь.",
  missing_installation: "Prism Launcher не найден. Укажите путь к приложению.",
  missing_instance: "Экземпляр недоступен. Проверьте настройки Prism и обновите список.",
  instance_unavailable: "Prism не может однозначно запустить этот экземпляр.",
  already_running: "Игра уже запущена или Prism обрабатывает предыдущий запрос.",
  spawn: "Не удалось выполнить действие. Проверьте путь и права доступа.",
};

export function usePrism(poll: boolean) {
  const native = isTauri();
  const [data, setData] = useState<Snapshot>();
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const active = useRef(false);

  const refresh = useCallback(async (action?: Action, background = false) => {
    if (!native || active.current) return;
    active.current = true;
    if (!background) {
      setBusy(true);
      setError(undefined);
    }
    try {
      const snapshot = action
        ? await invoke<Snapshot>("prism_action", { action })
        : await invoke<Snapshot>("prism_snapshot");
      setData(snapshot);
    } catch (cause) {
      if (!background) {
        setError(typeof cause === "string"
          ? errorMessages[cause] ?? "Не удалось связаться с Prism Launcher."
          : "Не удалось связаться с Prism Launcher.");
      }
    } finally {
      active.current = false;
      if (!background) setBusy(false);
    }
  }, [native]);

  useEffect(() => { void refresh(); }, [refresh]);
  useEffect(() => {
    if (!native || !poll) return;
    const timer = window.setInterval(() => {
      if (!document.hidden) void refresh(undefined, true);
    }, 5000);
    return () => window.clearInterval(timer);
  }, [native, poll, refresh]);

  return { native, data, error, busy, refresh };
}

export type Prism = ReturnType<typeof usePrism>;

export function boundInstances(prism: Prism, channel: Channel) {
  const data = prism.data;
  if (!data?.installation) return [];
  return data.bindings.flatMap((binding) => {
    if (binding.channel !== channel || binding.dataDir !== data.installation?.dataDir) return [];
    const instance = data.instances.find((item) => item.path === binding.instancePath && item.launchable);
    return instance ? [{ binding, instance }] : [];
  });
}
