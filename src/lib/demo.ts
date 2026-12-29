import { version } from "../../package.json";
import sampleClip from "../assets/demo.webm?url";
import type { InvokeArgs } from "@tauri-apps/api/core";
import type {
  Achievement,
  BackupPreferences,
  Capture,
  CaptureSelection,
  Console,
  DownloadEvent,
  Game,
  InstalledApp,
  InstallEvent,
  PageCursor,
  Profile,
  Settings,
} from "./api";
import { DemoDownloads } from "./demo-downloads";
import { defaultKeymap, parseKeymap } from "./keymap";

const HUES = [118, 200, 28, 280, 350, 170, 45, 220, 90, 320, 10, 250];

function art(label: string, hue: number, width: number, height: number): string {
  const square = width === height;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
<rect width="100%" height="100%" fill="hsl(${hue} 30% 22%)"/>
<rect y="${height * 0.62}" width="100%" height="${height * 0.38}" fill="hsl(${hue} 30% 16%)"/>
<text x="50%" y="${square ? height * 0.66 : height * 0.82}" text-anchor="middle" font-family="Segoe UI, sans-serif" font-weight="600" font-size="${Math.round(square ? width / 2.2 : width / 9)}" fill="#fff">${label}</text>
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
    productId: `9NDEMO${i}`,
    consoleInstallBytes: (20 + i * 11) * 1e9,
  };
});

/** Extra Game Pass-only titles that aren't in the played history. */
const GAME_PASS: Game[] = [
  ...GAMES.filter((g) => g.isGamePass),
  {
    titleId: "GP9001",
    name: "Clockwork Guardians",
    isGame: true,
    cover: art("Clockwork", 160, 360, 540),
    square: art("C", 160, 160, 160),
    hero: art("", 160, 1600, 600),
    logo: null,
    platforms: ["Xbox Series", "PC"],
    isGamePass: true,
    lastPlayed: null,
    achievements: { current: 0, total: 0, currentGamerscore: 0, totalGamerscore: 0 },
    hasAchievements: false,
    progress: 0,
    completion: "none",
    productId: "9NGPASS1",
    consoleDownloadBytes: 48e9,
  },
  {
    titleId: "GP9002",
    name: "Neon Drift Rally",
    isGame: true,
    cover: art("Neon Drift", 45, 360, 540),
    square: art("N", 45, 160, 160),
    hero: art("", 45, 1600, 600),
    logo: null,
    platforms: ["Xbox Series", "Xbox One"],
    isGamePass: true,
    lastPlayed: null,
    achievements: { current: 0, total: 0, currentGamerscore: 0, totalGamerscore: 0 },
    hasAchievements: false,
    progress: 0,
    completion: "none",
    productId: "9NGPASS2",
    consoleInstallBytes: 39e9,
  },
];

const catalog = [...new Map([...GAMES, ...GAME_PASS].map((game) => [game.productId, game])).values()];
const PLAYTIME = Object.fromEntries(GAMES.map((g, i) => [g.titleId, ((i * 7919) % 9000) + 45]));

function sampleCapture(i: number): Capture {
  const game = GAMES[i % 5]!;
  const clip = i % 3 !== 0;
  const hue = HUES[(i + 3) % HUES.length] ?? 120;
  return {
    id: `demo-${i}`,
    contentId: `demo-${i}`,
    kind: clip ? "clip" : "screenshot",
    titleId: game.titleId,
    titleName: game.name,
    date: new Date(now - i * day * 1.3).toISOString(),
    durationSeconds: clip ? 8 : null,
    width: clip ? 960 : 1920,
    height: clip ? 540 : 1080,
    thumbnail: art(game.name.split(" ")[0] ?? "", hue, 480, 270),
    media: clip ? sampleClip : art(game.name, hue, 1920, 1080),
    mediaExpiry: null,
    state: i === 15 ? "PendingUpload" : null,
    restricted: false,
    views: i % 4 === 0 ? 12 + i : 0,
    likes: i % 8 === 0 ? 2 : 0,
    device: i % 2 ? "Xbox Series X|S" : "Xbox One",
  };
}

let CAPTURES = Array.from({ length: 64 }, (_, i) => sampleCapture(i));
const DEMO_PAGE = 16;

const ROMAN = [
  "",
  " II",
  " III",
  " IV",
  " V",
  " VI",
  " VII",
  " VIII",
  " IX",
  " X",
  " XI",
  " XII",
  " XIII",
  " XIV",
];
const ACHIEVEMENTS: Achievement[] = Array.from({ length: 78 }, (_, i) => ({
  id: String(i + 1),
  name:
    ["First Steps", "Speed Demon", "Collector", "Night Owl", "Untouchable", "Completionist"][i % 6]! +
    ROMAN[Math.floor(i / 6)]!,
  description: [
    "Finish the prologue.",
    "Win a race without hitting a wall.",
    "Find every hidden collectible in a region.",
    "Play for an hour after midnight.",
    "Clear a boss fight without taking damage.",
    "Complete every side quest.",
  ][i % 6]!,
  lockedDescription: "Keep playing to find out.",
  unlocked: i < 41,
  isSecret: i === 50 || i === 61,
  gamerscore: [10, 20, 50, 15, 100, 30][i % 6]!,
  unlockDate: i < 41 ? new Date(now - i * day * 3).toISOString() : null,
  icon: art("★", HUES[i % HUES.length] ?? 120, 120, 120),
  rarity: { category: i % 4 === 0 ? "Rare" : "Common", percentage: [62.4, 31, 8.1, 3.6][i % 4]! },
  progressCurrent: i === 45 ? "3" : null,
  progressTarget: i === 45 ? "10" : null,
}));

const CONSOLES: Console[] = [
  {
    id: "DEMO1",
    name: "Living room",
    model: "Xbox Series X",
    powerState: "On",
    streamingEnabled: true,
    remoteManagementEnabled: true,
    storage: [
      { name: "Internal", isDefault: true, freeBytes: 312e9, totalBytes: 802e9 },
      { name: "Expansion Card", isDefault: false, freeBytes: 640e9, totalBytes: 920e9 },
    ],
  },
  {
    id: "DEMO2",
    name: "Bedroom",
    model: "Xbox One S",
    powerState: "Off",
    streamingEnabled: false,
    remoteManagementEnabled: false,
    storage: [{ name: "Internal", isDefault: true, freeBytes: 120e9, totalBytes: 365e9 }],
  },
  {
    id: "DEMO3",
    name: "Office",
    model: "Xbox Series S",
    powerState: "ConnectedStandby",
    streamingEnabled: true,
    remoteManagementEnabled: true,
    storage: [{ name: "Internal", isDefault: true, freeBytes: 88e9, totalBytes: 364e9 }],
  },
];

const APPS: InstalledApp[] = GAMES.slice(0, 8).map((g, i) => ({
  productId: `9NDEMO${i}`,
  titleId: g.titleId,
  name: g.name,
  isGame: true,
  sizeBytes: (20 + i * 11) * 1e9,
  lastActive: g.lastPlayed,
  instanceId: `{DE000000-0000-0000-0000-000000000001}#DE000000-0000-0000-0000-00000000000${i}`,
}));

const PROFILE: Profile = { gamertag: "GreenroomDemo", gamerscore: 48210, gamerpic: art("G", 118, 128, 128) };

const DEMO_INSTALLS: InstallEvent[] = [
  {
    eventType: "InstallStarted",
    eventTime: new Date().toISOString(),
    productId: "9NGPASS1",
    instanceId: "{DE000000-0000-0000-0000-000000000001}#INSTALL-1",
    titleId: "GP9001",
    name: "Clockwork Guardians",
    totalBytes: 48e9,
    streamedBytes: 18e9,
    readyToPlayBytes: 16e9,
    transferState: "Downloading",
    progress: 18 / 48,
  },
];

const demoConsoles = new Map(
  CONSOLES.map(({ id }) => [
    id,
    {
      apps: [...APPS],
      queue: id === "DEMO1" ? DEMO_INSTALLS : ([] as InstallEvent[]),
    },
  ]),
);

function demoStoreMarket(): string {
  try {
    return globalThis.localStorage?.getItem("greenroom.storeMarket") || "US";
  } catch {
    return "US";
  }
}

const settings: Settings = {
  version: version + "-demo",
  downloadDirectory: "~/Downloads",
  customDownloadDirectory: false,
  backupDirectory: null,
  dataDirectory: "~/.local/share/io.github.7splay.Greenroom",
  storeMarket: demoStoreMarket(),
  background: false,
  autostart: false,
};

// Xbox still has the first two of these, but it deleted the older ones.
const downloads = new DemoDownloads([5, 12, 72, 75, 79, 83].map(sampleCapture));

async function png(capture: Capture): Promise<Blob> {
  const img = new Image();
  img.src = capture.media ?? "";
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = img.naturalWidth;
  canvas.height = img.naturalHeight;
  canvas.getContext("2d")!.drawImage(img, 0, 0);
  return new Promise((resolve, reject) =>
    canvas.toBlob(
      (blob) => (blob ? resolve(blob) : reject(new Error("Could not prepare screenshot."))),
      "image/png",
    ),
  );
}

const wait = <T>(value: T, ms = 250) => new Promise<T>((resolve) => setTimeout(() => resolve(value), ms));

export async function demoInvoke<T>(command: string, input?: InvokeArgs): Promise<T> {
  const args = (input ?? {}) as Record<string, unknown>;
  const consoleData = demoConsoles.get(String(args.deviceId));
  const respond = (value: unknown, ms?: number) => wait(value, ms) as Promise<T>;
  switch (command) {
    case "restore":
      // Long enough to see the loading screen.
      return respond({ xuid: "2533274800000000", gamertag: "GreenroomDemo" }, 1200);
    case "sign_in":
    case "account":
      return respond({ xuid: "2533274800000000", gamertag: "GreenroomDemo" });
    case "profile":
      return respond(PROFILE);
    case "capture_page": {
      const kind = args.kind as Capture["kind"];
      const skip = (args.cursor as PageCursor | null)?.skip ?? 0;
      const all = CAPTURES.filter((c) => c.kind === kind);
      const items = all.slice(skip, skip + DEMO_PAGE);
      const next = skip + DEMO_PAGE < all.length ? { continuation: null, skip: skip + DEMO_PAGE } : null;
      return respond({ items, next });
    }
    case "delete_captures": {
      const ids = (args.captures as Capture[]).map((c) => c.id);
      CAPTURES = CAPTURES.filter((c) => !ids.includes(c.id));
      return respond({ deleted: ids, failed: [] }, 500);
    }
    case "remote_command": {
      const device = CONSOLES.find((c) => c.id === args.deviceId);
      if (device && String(args.action).startsWith("power.")) {
        device.powerState = args.action === "power.turnOff" ? "ConnectedStandby" : "On";
      }
      return respond({ opId: "demo-op" }, 120);
    }
    case "launch_app":
      return respond({ opId: "demo-op" }, 120);
    case "install_app": {
      if (!consoleData) return respond(null);
      const { queue } = consoleData;
      const pid = String(args.productId ?? "");
      const match = catalog.find((g) => g.productId === pid);
      if (match && !queue.some((e) => e.productId === pid)) {
        queue.push({
          eventType: "InstallStarted",
          eventTime: new Date().toISOString(),
          productId: pid,
          instanceId: `{DE000000-0000-0000-0000-000000000001}#${pid}`,
          titleId: match.titleId,
          name: match.name,
          totalBytes: match.consoleInstallBytes ?? 36e9,
          streamedBytes: 0,
          readyToPlayBytes: 12e9,
          transferState: "Queued",
          progress: 0,
        });
      }
      return respond({ opId: "demo-op" }, 120);
    }
    case "install_events": {
      if (!consoleData) return respond([]);
      const { queue, apps } = consoleData;
      // Only the first queued game advances.
      const item = queue[0];
      if (item) {
        item.transferState = "Downloading";
        if (item.totalBytes && item.streamedBytes != null && item.streamedBytes < item.totalBytes) {
          item.streamedBytes = Math.min(item.totalBytes, item.streamedBytes + 2.5e9);
          item.progress = item.streamedBytes / item.totalBytes;
          item.eventTime = new Date().toISOString();
          if (item.streamedBytes >= item.totalBytes) {
            queue.shift();
            apps.unshift({
              name: item.name,
              productId: item.productId,
              titleId: item.titleId,
              instanceId: item.instanceId,
              isGame: true,
              sizeBytes: item.totalBytes,
              lastActive: null,
            });
          }
        }
      }
      return respond(
        queue.map((e) => ({ ...e })),
        120,
      );
    }
    case "remote_status":
      return respond({ state: "succeeded", message: null });
    case "uninstall_app": {
      if (!consoleData) return respond(null);
      const { apps, queue } = consoleData;
      const download = queue.findIndex((item) => item.instanceId === args.instanceId);
      if (download >= 0) queue.splice(download, 1);
      const index = apps.findIndex((a) => a.instanceId === args.instanceId);
      if (index >= 0) apps.splice(index, 1);
      return respond({ opId: "demo-op" }, 400);
    }
    case "installed_apps":
      return respond([...(consoleData?.apps ?? [])]);
    case "watch_downloads":
      return respond(downloads.watch(args.updates as (event: DownloadEvent) => void), 0);
    case "save_captures":
      downloads.save(args.captures as Capture[]);
      return respond(undefined, 0);
    case "save_matching":
      return respond(downloads.saveMatching(CAPTURES, args.selection as CaptureSelection));
    case "cancel_downloads":
      return respond(downloads.cancel(args.id as string | undefined), 0);
    case "retry_download":
    case "dismiss_failed":
      return respond(undefined, 0);
    case "configure_backup":
      return respond(downloads.configure(args.preferences as BackupPreferences), 0);
    case "back_up_now":
      return respond(downloads.check(), 0);
    case "copy_screenshot": {
      if (!navigator.clipboard?.write || !globalThis.ClipboardItem)
        throw new Error("Image copy requires a browser with clipboard access on localhost or HTTPS.");
      await navigator.clipboard.write([new ClipboardItem({ "image/png": png(args.capture as Capture) })]);
      return undefined as T;
    }
    case "reveal_path": {
      const path = String(args.path);
      const capture = downloads.saved(path);
      if (!capture) throw new Error("Sample unavailable. Try downloading it again.");
      const link = document.createElement("a");
      link.download = path;
      link.href = capture.kind === "clip" ? sampleClip : URL.createObjectURL(await png(capture));
      link.click();
      if (capture.kind === "screenshot") setTimeout(() => URL.revokeObjectURL(link.href), 30000);
      return undefined as T;
    }
    case "fresh_capture":
      return respond(args.capture);
    case "list_games":
      return respond(GAMES);
    case "game_pass_ids": {
      const tier = String(args.tier ?? "ultimate");
      const slice =
        tier === "essential" ? GAME_PASS.slice(0, 4) : tier === "premium" ? GAME_PASS.slice(0, 8) : GAME_PASS;
      return respond(
        slice.map((g) => g.productId).filter((id): id is string => !!id),
        120,
      );
    }
    case "game_pass_dates":
      return respond(
        {
          titleIds: Object.fromEntries(
            GAME_PASS.flatMap((game) =>
              game.productId ? [[game.productId.toLowerCase(), game.titleId]] : [],
            ),
          ),
          dates: Object.fromEntries(
            GAME_PASS.flatMap((game, i) =>
              game.productId ? [[game.productId.toLowerCase(), Date.now() - (i * i + 1) * 86400000]] : [],
            ),
          ),
        },
        120,
      );
    case "game_pass_news": {
      // Dates in days from now. The first tier has nothing that leaves.
      const dated = (days: Array<[number, number]>) =>
        Object.fromEntries(
          days.map(([i, day]) => [GAME_PASS[i]!.productId!.toLowerCase(), Date.now() + day * 86400000]),
        );
      return respond({
        added: dated([
          [1, -20],
          [GAME_PASS.length - 1, -2],
          [GAME_PASS.length - 2, -9],
        ]),
        leaving: dated([
          [5, 3],
          [6, 17],
        ]),
      });
    }
    case "game_pass_products": {
      const ids = new Set((args.ids as string[] | undefined) ?? []);
      return respond(
        GAME_PASS.filter((g) => g.productId && ids.has(g.productId)),
        200,
      );
    }
    case "search_store": {
      const q = String(args.query ?? "")
        .trim()
        .toLowerCase();
      const hits = catalog
        .filter((g) => !q || g.name.toLowerCase().includes(q))
        .slice(0, 12)
        .map((g, i) => ({
          ...g,
          productId: g.productId ?? `9SEARCH${g.titleId}`,
          storeKind: (i % 5 === 4 ? "consumable" : i % 4 === 3 ? "dlc" : "game") as
            "game" | "dlc" | "consumable",
          storePrice:
            i % 4 === 0
              ? { currencyCode: "USD", listPrice: 0, msrp: 0 }
              : i % 3 === 0
                ? { currencyCode: "USD", listPrice: 19.99, msrp: 59.99 }
                : { currencyCode: "USD", listPrice: 14.99, msrp: 14.99 },
        }));
      return respond(hits, 200);
    }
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
        productId: [...GAMES, ...GAME_PASS].find((g) => g.titleId === args.titleId)?.productId ?? null,
      });
    case "achievements":
      return respond(ACHIEVEMENTS);
    case "list_consoles":
      return respond(structuredClone(CONSOLES));
    case "get_keymap": {
      try {
        const raw = globalThis.localStorage?.getItem("greenroom.keymap");
        return respond(raw ? parseKeymap(JSON.parse(raw)) : defaultKeymap(), 0);
      } catch {
        return respond(defaultKeymap(), 0);
      }
    }
    case "save_keymap": {
      const parsed = parseKeymap(args.keymap);
      try {
        globalThis.localStorage?.setItem("greenroom.keymap", JSON.stringify(parsed));
      } catch {
        // Ignore storage errors in demo mode.
      }
      return respond(parsed, 0);
    }
    case "open_stream_window": {
      const consoleId = String(args.consoleId ?? "");
      const name = String(args.name ?? "Xbox");
      const url = new URL(globalThis.location.href);
      url.search = `?streamDemo=1&consoleId=${encodeURIComponent(consoleId)}&name=${encodeURIComponent(name)}`;
      url.hash = "";
      // Open synchronously inside the click stack so browsers don't block the popup.
      const popup = globalThis.open?.(
        url.toString(),
        `greenroom-stream-${consoleId}`,
        "width=1280,height=800,resizable=yes",
      );
      if (!popup) {
        globalThis.dispatchEvent(new CustomEvent("greenroom:stream-demo", { detail: { consoleId, name } }));
      }
      return Promise.resolve(undefined as T);
    }
    case "settings":
    case "choose_download_directory":
    case "reset_download_directory":
      return respond({ ...settings });
    case "set_store_market": {
      const market = String(args.market ?? "US")
        .trim()
        .toUpperCase();
      settings.storeMarket = market || "US";
      try {
        globalThis.localStorage?.setItem("greenroom.storeMarket", settings.storeMarket);
      } catch {
        // Ignore storage errors in demo mode.
      }
      return respond({ ...settings }, 80);
    }
    case "set_background":
      settings.background = !!args.enabled;
      settings.autostart &&= settings.background;
      return respond({ ...settings }, 80);
    case "set_autostart":
      settings.autostart = !!args.enabled;
      return respond({ ...settings }, 80);
    case "open_store_page": {
      const pid = String(args.productId ?? "").trim();
      if (/^[A-Za-z0-9]{1,32}$/.test(pid)) {
        const game = catalog.find((g) => g.productId === pid);
        if (game)
          globalThis.open?.(
            `https://www.xbox.com/en-US/search?q=${encodeURIComponent(game.name)}`,
            "_blank",
            "noopener,noreferrer",
          );
      }
      return respond(undefined, 0);
    }
    case "copy_redacted_log":
      return respond(0);
    case "sign_out":
      return respond(downloads.stop(), 0);
    case "log_ui":
    case "reveal_log":
      return respond(undefined, 0);
    default:
      throw { kind: "message", message: `${command} isn't available in demo mode.` };
  }
}
