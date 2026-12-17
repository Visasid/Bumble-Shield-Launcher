import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./style.css";

import { readHeroBackground } from "./portal";

async function preload() {
  const url = await readHeroBackground();
  if (!url) return;
  const image = new Image();
  image.src = url;
  try {
    await image.decode();
  } catch {
    if (url.startsWith("blob:")) URL.revokeObjectURL(url);
    return;
  }
  return url;
}

// Keep a single background for the session, including when local decoding is slow.
const ready = preload().catch(() => undefined);
void Promise.race([
  ready,
  new Promise<undefined>((resolve) => setTimeout(resolve, 800)),
]).then((background) => {
  if (!background) void ready.then(url => {
    if (url?.startsWith("blob:")) URL.revokeObjectURL(url);
  });
  createRoot(document.getElementById("root")!).render(<App background={background} />);
});
