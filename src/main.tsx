import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./style.css";

import { readHeroBackground } from "./portal";

async function preload() {
  const url = await readHeroBackground();
  if (!url) return;
  const image = new Image();
  image.src = url;
  await image.decode();
  return url;
}

// Pin the first frame for this session, even if a slow download finishes later.
void Promise.race([
  preload().catch(() => undefined),
  new Promise<undefined>((resolve) => setTimeout(resolve, 2200)),
]).then((background) => {
  createRoot(document.getElementById("root")!).render(<App background={background} />);
});
