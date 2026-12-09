/**
 * Sample data for `npm run dev:demo`: lets you work on the UI in a browser or the app
 * without signing in. Never used in release builds.
 */
import type { InvokeArgs } from "@tauri-apps/api/core";
import type { Achievement, Capture, Console, Game, Profile, Settings } from "./api";

const HUES = [118, 200, 28, 280, 350, 170, 45, 220, 90, 320, 10, 250];

function art(label: string, hue: number, width: number, height: number): string {
  const square = width === height;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="hsl(${hue} 60% 38%)"/><stop offset="1" stop-color="hsl(${(hue + 40) % 360} 55% 12%)"/></linearGradient></defs>
<rect width="100%" height="100%" fill="url(#g)"/>
<circle cx="${width * 0.78}" cy="${height * 0.22}" r="${Math.min(width, height) * 0.32}" fill="hsl(${hue} 70% 60% / .18)"/>
<text x="50%" y="${square ? height * 0.66 : height * 0.82}" text-anchor="middle" font-family="sans-serif" font-weight="800" font-size="${Math.round(square ? width / 2.2 : width / 9)}" fill="#fff">${label}</text>
</svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

const NAMES = [
  ["Forza Horizon 5", ["Xbox Series", "PC"], true],
  ["Halo Infinite", ["Xbox Series", "PC"], true],
  ["Starfield", ["Xbox Series", "PC"], true],
  ["Hollow Knight", ["Xbox One", "PC"], false],
  ["Minecraft", ["Xbox One", "Mobile", "PC"], false],
  ["Sea of Thieves", ["Xbox Series", "PC"], true],
  ["Cuphead", ["Xbox One", "PC"], false],
  ["Gears 5", ["Xbox One", "PC"], true],
  ["Celeste", ["Xbox One"], false],
  ["Grounded", ["Xbox Series", "PC"], true],
  ["Hades", ["Xbox Series"], true],
  ["Ori and the Will of the Wisps", ["Xbox One", "PC"], false],
  ["Mass Effect 2", ["Xbox 360"], false],
  ["Tetris Effect", ["Xbox Series", "PC"], true],
] as const;

const day = 86_400_000;
const now = Date.now();

const GAMES: Game[] = NAMES.map(([name, platforms, pass], i) => {
  const hue = HUES[i % HUES.length] ?? 120;
  const total = 20 + i * 5;
  const current = i === 3 || i === 8 ? total : Math.round((total * ((i * 37) % 100)) / 100);
  const short = name.split(" ").slice(0, 2).join(" ");
  return {
    titleId: String(1_000_000 + i),
    name,
    isGame: true,
    cover: art(short, hue, 360, 540),
    square: art(short.slice(0, 1), hue, 160, 160),
    hero: art("", hue, 1600, 600),
    logo: null,
    platforms: [...platforms],
    isGamePass: pass,
    lastPlayed: new Date(now - i * i * day * 1.7 - 3_600_000).toISOString(),
    achievements: {
      current,
      total,
      currentGamerscore: Math.round((current / total) * 1000),
      totalGamerscore: 1000,
    },
    hasAchievements: true,
    progress: current / total,
    completion: current === total ? "completed" : current > 0 ? "inProgress" : "notStarted",
  };
});

const PLAYTIME = Object.fromEntries(GAMES.map((g, i) => [g.titleId, ((i * 7919) % 9000) + 45]));

const CAPTURES: Capture[] = Array.from({ length: 10 }, (_, i) => {
  const game = GAMES[i % 5]!;
  const clip = i % 3 !== 0;
  const hue = HUES[(i + 3) % HUES.length] ?? 120;
  return {
    id: `demo-${i}`,
    contentId: `demo-${i}`,
    kind: clip ? "clip" : "screenshot",
    titleId: game.titleId,
    titleName: game.name,
    date: new Date(now - i * day * 2.3).toISOString(),
    durationSeconds: clip ? 30 + i * 4 : null,
    width: 1920,
    height: 1080,
    thumbnail: art(game.name.split(" ")[0] ?? "", hue, 480, 270),
    media: clip ? null : art(game.name, hue, 1920, 1080),
    mediaExpiry: null,
  };
});

const ACHIEVEMENTS: Achievement[] = Array.from({ length: 12 }, (_, i) => ({
  id: String(i + 1),
  name:
    ["First Steps", "Speed Demon", "Collector", "Night Owl", "Untouchable", "Completionist"][i % 6]! +
    (i > 5 ? " II" : ""),
  description: "Do something memorable in the game.",
  lockedDescription: "Keep playing to find out.",
  unlocked: i < 7,
  isSecret: i === 10,
  gamerscore: [10, 20, 50, 15, 100, 30][i % 6]!,
  unlockDate: i < 7 ? new Date(now - i * day * 9).toISOString() : null,
  icon: art("★", HUES[i % HUES.length] ?? 120, 120, 120),
  rarity: { category: i % 4 === 0 ? "Rare" : "Common", percentage: [62.4, 31, 8.1, 3.6][i % 4]! },
  progressCurrent: i === 9 ? "3" : null,
  progressTarget: i === 9 ? "10" : null,
}));

const CONSOLES: Console[] = [
  {
    id: "DEMO1",
    name: "Living room",
    model: "Xbox Series X",
    powerState: "ConnectedStandby",
    streamingEnabled: true,
    remoteManagementEnabled: true,
    storage: [{ name: "Internal", isDefault: true, freeBytes: 312e9, totalBytes: 802e9 }],
  },
];

const PROFILE: Profile = { gamertag: "GreenroomDemo", gamerscore: 48210, gamerpic: art("G", 118, 128, 128) };

const settings: Settings = {
  version: "0.1.0-demo",
  downloadDirectory: "~/Downloads",
  customDownloadDirectory: false,
  dataDirectory: "~/.local/share/io.github.7splay.Greenroom",
};

const wait = <T>(value: T, ms = 250) => new Promise<T>((resolve) => setTimeout(() => resolve(value), ms));

export async function demoInvoke<T>(command: string, input?: InvokeArgs): Promise<T> {
  const args = (input ?? {}) as Record<string, unknown>;
  const respond = (value: unknown, ms?: number) => wait(value, ms) as Promise<T>;
  switch (command) {
    case "restore":
    case "sign_in":
    case "account":
      return respond({ xuid: "2533274800000000", gamertag: "GreenroomDemo" });
    case "profile":
      return respond(PROFILE);
    case "list_captures":
      return respond({ items: CAPTURES, failures: [] });
    case "fresh_capture":
      return respond(args.capture);
    case "list_games":
      return respond(GAMES);
    case "playtime":
      return respond(PLAYTIME);
    case "title_detail":
      return respond({
        description: null,
        shortDescription: "Sample data for demo mode. Sign in to see your real library.",
        developerName: "Demo Studio",
        publisherName: "Demo Publishing",
        releaseDate: "2021-11-09T00:00:00Z",
        genres: ["Action", "Adventure"],
      });
    case "achievements":
      return respond(ACHIEVEMENTS);
    case "list_consoles":
      return respond(CONSOLES);
    case "settings":
    case "choose_download_directory":
    case "reset_download_directory":
      return respond(settings);
    case "copy_redacted_log":
      return respond(0);
    case "sign_out":
    case "log_ui":
    case "reveal_path":
    case "reveal_log":
      return respond(undefined, 0);
    default:
      throw { kind: "message", message: `${command} isn't available in demo mode.` };
  }
}
