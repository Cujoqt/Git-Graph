// Records the demo's live graph into docs/media/live-graph.gif.
// Run `npm run build:demo` first. Needs ffmpeg and Playwright's Chromium.
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright";
import { preview } from "vite";

const OUT = "docs/media/live-graph.gif";
const SIZE = { width: 960, height: 640 };
const SECONDS = 10;

const server = await preview({ mode: "demo", preview: { port: 4173, strictPort: true } });
const url = server.resolvedUrls.local[0];
const videos = mkdtempSync(join(tmpdir(), "git-graph-demo-"));
const browser = await chromium.launch();
try {
  const context = await browser.newContext({
    viewport: SIZE,
    recordVideo: { dir: videos, size: SIZE },
  });
  const outside = [];
  context.on("request", (request) => {
    if (new URL(request.url()).origin !== new URL(url).origin) outside.push(request.url());
  });
  const page = await context.newPage();
  const started = Date.now();
  await page.goto(url);
  await page.getByRole("button", { name: "Sign in with GitHub" }).click();
  await page.getByRole("button", { name: "Watch Git-Graph" }).click();
  await page.getByRole("img", { name: "Branch graph" }).waitFor();
  // Let the entrance finish, then keep only what follows.
  await page.waitForTimeout(2000);
  const skip = (Date.now() - started) / 1000;
  await page.waitForTimeout(SECONDS * 1000);
  const video = page.video();
  await context.close();
  if (outside.length > 0) throw new Error(`The demo asked for ${outside.join(", ")}`);

  const filter =
    "fps=8,split[a][b];[a]palettegen=max_colors=64:stats_mode=diff[p];" +
    "[b][p]paletteuse=dither=none:diff_mode=rectangle";
  execFileSync(
    "ffmpeg",
    ["-y", "-v", "error", "-ss", `${skip}`, "-t", `${SECONDS}`, "-i", await video.path(),
      "-vf", filter, "-loop", "0", OUT],
    { stdio: "inherit" },
  );
  console.log(`${OUT}: ${(statSync(OUT).size / 1e6).toFixed(2)} MB`);
} finally {
  await browser.close();
  await server.close();
  rmSync(videos, { recursive: true, force: true });
}
