import type { CSSProperties } from "react";
import type { SeasonTheme } from "../portal";

export function color(value?: string | null) {
  return value && /^#[\da-f]{6}$/i.test(value) ? value : undefined;
}

export function seasonFrame(theme?: SeasonTheme): CSSProperties {
  return { "--frame-start": color(theme?.color1), "--frame-end": color(theme?.color2) } as CSSProperties;
}
