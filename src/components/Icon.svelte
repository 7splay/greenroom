<script lang="ts" module>
  const PATHS = {
    captures:
      "M4 6.5A2.5 2.5 0 0 1 6.5 4h11A2.5 2.5 0 0 1 20 6.5v11a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 17.5zM10 9.2v5.6l4.8-2.8z",
    games:
      "M7.5 7h9a4.5 4.5 0 0 1 4.4 5.4l-.9 4.4a2.3 2.3 0 0 1-4 1l-1.8-2.3h-4.4L8 17.8a2.3 2.3 0 0 1-4-1l-.9-4.4A4.5 4.5 0 0 1 7.5 7zM8 10v3M6.5 11.5h3M15.5 10.5h.01M17 12.5h.01",
    consoles: "M7 3h10v18H7zM10 7h4M12 17h.01",
    settings:
      "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM10.29 5.62L10.56 2.91L13.44 2.91L13.71 5.62A6.6 6.6 0 0 1 16.67 7.33L19.15 6.21L20.59 8.7L18.38 10.29A6.6 6.6 0 0 1 18.38 13.71L20.59 15.3L19.15 17.79L16.67 16.67A6.6 6.6 0 0 1 13.71 18.38L13.44 21.09L10.56 21.09L10.29 18.38A6.6 6.6 0 0 1 7.33 16.67L4.85 17.79L3.41 15.3L5.62 13.71A6.6 6.6 0 0 1 5.62 10.29L3.41 8.7L4.85 6.21L7.33 7.33A6.6 6.6 0 0 1 10.29 5.62Z",
    refresh: "M20 11a8 8 0 0 0-14.3-4.6L4 8M4 4v4h4M4 13a8 8 0 0 0 14.3 4.6L20 16M20 20v-4h-4",
    grid: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
    list: "M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01",
    shuffle:
      "M3 6h2c6 0 7 12 13 12h3m-3-3 3 3-3 3M3 18h2c2 0 3.5-1.6 5-3.6M14 9.6C15.5 7.6 16.5 6 18 6h3m-3-3 3 3-3 3",
    search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4",
    download: "M12 4v11M7 10l5 5 5-5M5 20h14",
    link: "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1",
    folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
    play: "M8 5.5v13l10.5-6.5z",
    close: "M6 6l12 12M18 6L6 18",
    back: "M15 5l-7 7 7 7",
    chevron: "M6 9l6 6 6-6",
    trophy: "M8 4h8v5a4 4 0 0 1-8 0zM8 6H5a3 3 0 0 0 3 4M16 6h3a3 3 0 0 1-3 4M12 13v4M8.5 20h7M10 17h4v3h-4z",
    clock: "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM12 8v4l3 2",
    check: "M5 12.5l4.5 4.5L19 7.5",
    filter: "M4 5h16l-6 7.5V19l-4-2v-4.5z",
    sort: "M7 4v16M4 7l3-3 3 3M17 20V4M14 17l3 3 3-3",
    sortAscending: "M6 20V4M2 8l4-4 4 4M13 6h3M13 12h6M13 18h9",
    sortDescending: "M6 4v16M2 16l4 4 4-4M13 6h9M13 12h6M13 18h3",
    copy: "M9 9h10v11H9zM5 15V4h10",
    logout: "M15 4h4v16h-4M10 8l-4 4 4 4M6 12h10",
    external: "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6",
    alert: "M12 4l9 16H3zM12 10v4M12 17h.01",
    info: "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM12 11v5M12 8h.01",
    lock: "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
    image: "M4 5h16v14H4zM4 16l5-5 4 4 2-2 5 5M15 9h.01",
    film: "M4 5h16v14H4zM8 5v14M16 5v14M4 9.5h4M4 14.5h4M16 9.5h4M16 14.5h4",
    power: "M12 3v8M6.3 6.6a8 8 0 1 0 11.4 0",
    trash: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6",
    select: "M4 4h16v16H4zM8 12l3 3 5-6",
    gamepad:
      "M7.5 7h9a4.5 4.5 0 0 1 4.4 5.4l-.9 4.4a2.3 2.3 0 0 1-4 1l-1.8-2.3h-4.4L8 17.8a2.3 2.3 0 0 1-4-1l-.9-4.4A4.5 4.5 0 0 1 7.5 7z",
    volumeUp: "M4 9h4l5-4v14l-5-4H4zM16 9a4 4 0 0 1 0 6M18.5 6.5a7.5 7.5 0 0 1 0 11",
    volumeDown: "M4 9h4l5-4v14l-5-4H4zM16 9a4 4 0 0 1 0 6",
    mute: "M4 9h4l5-4v14l-5-4H4zM16 9l5 6M21 9l-5 6",
    pause: "M7 5h3v14H7zM14 5h3v14h-3z",
    next: "M6 5l9 7-9 7zM17 5v14",
    previous: "M18 5l-9 7 9 7zM7 5v14",
    home: "M4 11l8-7 8 7M6 9.5V20h12V9.5",
    menu: "M5 7h14M5 12h14M5 17h14",
    view: "M5 5h6v6H5zM13 13h6v6h-6z",
    apps: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
    restart: "M20 12a8 8 0 1 1-2.3-5.6M20 4v4h-4",
    sparkle: "M12 3l2 5.5L19.5 10.5 14 12.5 12 18l-2-5.5L4.5 10.5 10 8.5z",
  } as const;
  export type IconName = keyof typeof PATHS;
  const FILLED = new Set<string>(["play", "pause", "next", "previous"]);
</script>

<script lang="ts">
  let { name, size = 20, stroke = 2.2 }: { name: IconName; size?: number; stroke?: number } = $props();
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width={stroke}
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <path d={PATHS[name]} fill={FILLED.has(name) ? "currentColor" : "none"} />
</svg>

<style>
  .icon {
    flex: none;
    display: block;
  }
</style>
