<script lang="ts">
  import { onMount } from "svelte";
  import { formatKeyCode } from "../lib/keymap";
  import { KEYMAP_STORAGE_KEY, keymap } from "../lib/keymap.svelte";
  import {
    BUTTON_ACTIONS,
    installVirtualGamepadDriver,
    VIRTUAL_GAMEPAD_ID,
    type VirtualGamepadController,
  } from "../lib/virtual-gamepad";

  let {
    consoleName = "Xbox",
    onclose,
  }: {
    consoleName?: string;
    onclose?: () => void;
  } = $props();

  const BUTTON_NAMES = [
    "0 · A",
    "1 · B",
    "2 · X",
    "3 · Y",
    "4 · LB",
    "5 · RB",
    "6 · LT",
    "7 · RT",
    "8 · View",
    "9 · Menu",
    "10 · LS",
    "11 · RS",
    "12 · D-Up",
    "13 · D-Down",
    "14 · D-Left",
    "15 · D-Right",
    "16 · Xbox",
  ];

  type PadView = {
    id: string;
    index: number;
    connected: boolean;
    mapping: string;
    timestamp: number;
    axes: number[];
    buttons: Array<{ pressed: boolean; value: number }>;
    isVirtual: boolean;
  };

  let pads = $state<PadView[]>([]);
  let virtualEnabled = $state(false);
  let badgeHidden = $state(false);
  let lastEvent = $state("Waiting for gamepad event…");
  let typedLog = $state("");
  let driver: VirtualGamepadController | null = null;
  let usesHostScript = $state(false);

  const toggleLabel = $derived(formatKeyCode(keymap.bindings.toggle));
  const badgeLabel = $derived(formatKeyCode(keymap.bindings.badge));

  function readHostDriverState(): boolean | null {
    const host = (window as unknown as { __greenroomVirtualController?: { isEnabled?: () => boolean } })
      .__greenroomVirtualController;
    return host?.isEnabled ? host.isEnabled() : null;
  }

  function toggleVirtual() {
    const host = (window as unknown as { __greenroomVirtualController?: { toggle?: () => void } })
      .__greenroomVirtualController;
    if (host?.toggle) {
      host.toggle();
      return;
    }
    driver?.toggle();
  }

  onMount(() => {
    void keymap.load();

    // If Rust's initialization_script already installed the virtual controller, observe it;
    // otherwise install the local browser driver for `npm run dev:demo`.
    const hostEnabled = readHostDriverState();
    if (hostEnabled !== null) {
      usesHostScript = true;
      virtualEnabled = hostEnabled;
    } else {
      driver = installVirtualGamepadDriver(
        keymap.bindings,
        (on) => {
          virtualEnabled = on;
        },
        (hidden) => {
          badgeHidden = hidden;
        },
      );
    }

    const onConnected = (e: Event) => {
      const gp = (e as GamepadEvent).gamepad;
      lastEvent = `gamepadconnected: #${gp?.index ?? "?"} ${gp?.id ?? ""}`;
    };
    const onDisconnected = (e: Event) => {
      const gp = (e as GamepadEvent).gamepad;
      lastEvent = `gamepaddisconnected: #${gp?.index ?? "?"} ${gp?.id ?? ""}`;
    };
    const onPageKey = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      typedLog = `Page received keydown: ${e.code} (${e.key})`;
    };

    const onStorage = (e: StorageEvent) => {
      if (e.key === KEYMAP_STORAGE_KEY) void keymap.load();
    };

    window.addEventListener("gamepadconnected", onConnected);
    window.addEventListener("gamepaddisconnected", onDisconnected);
    window.addEventListener("keydown", onPageKey);
    window.addEventListener("storage", onStorage);

    let frame = 0;
    const tick = () => {
      const hostState = readHostDriverState();
      if (hostState !== null) virtualEnabled = hostState;

      const list = navigator.getGamepads?.() ?? [];
      const next: PadView[] = [];
      for (const gp of list) {
        if (!gp) continue;
        next.push({
          id: gp.id,
          index: gp.index,
          connected: gp.connected,
          mapping: gp.mapping,
          timestamp: gp.timestamp,
          axes: Array.from(gp.axes),
          buttons: Array.from(gp.buttons, (b) => ({ pressed: b.pressed, value: b.value })),
          isVirtual: gp.id === VIRTUAL_GAMEPAD_ID,
        });
      }
      pads = next;
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);

    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("gamepadconnected", onConnected);
      window.removeEventListener("gamepaddisconnected", onDisconnected);
      window.removeEventListener("keydown", onPageKey);
      window.removeEventListener("storage", onStorage);
      driver?.destroy();
    };
  });

  $effect(() => {
    if (driver) driver.setBindings(keymap.bindings);
  });
</script>

<svelte:head>
  <title>Remote Play — {consoleName}</title>
</svelte:head>

<main class="demo-stream">
  <header class="head">
    <div>
      <p class="eyebrow">Demo Mode · Remote Play Test Harness</p>
      <h1>Remote Play — {consoleName}</h1>
      <p class="sub">
        Press <kbd>{toggleLabel}</kbd> (or click Toggle) to turn the virtual W3C gamepad on or off.
        {#if usesHostScript}<span>Using injected Tauri initialization script.</span>{/if}
      </p>
    </div>
    <div class="head-actions">
      <button class="btn" class:primary={virtualEnabled} onclick={toggleVirtual}>
        Virtual controller: {virtualEnabled ? "ON" : "OFF"} ({toggleLabel})
      </button>
      {#if onclose}
        <button class="btn" onclick={onclose}>Close</button>
      {/if}
    </div>
  </header>

  <section class="status-bar">
    <div class="pill" class:on={virtualEnabled}>
      <span class="dot"></span>
      {#if !virtualEnabled}
        Controller OFF · Press {toggleLabel}
      {:else if badgeHidden}
        Badge hidden · {badgeLabel} to show
      {:else}
        Controller ON · {toggleLabel} to disable · {badgeLabel} to hide
      {/if}
    </div>
    <span class="meta">{lastEvent}</span>
    <span class="meta">{typedLog || "Unmapped keys / Esc still reach the page"}</span>
  </section>

  <section class="probe">
    <label for="demo-text">Text field test (mapped keys must stay typeable here):</label>
    <input id="demo-text" type="text" placeholder="Type WASD / Space here…" />
  </section>

  {#if !pads.length}
    <div class="empty-box">
      No active gamepad in <code>navigator.getGamepads()</code>. Press <kbd>{toggleLabel}</kbd> or connect a physical
      controller.
    </div>
  {:else}
    {#each pads as pad (pad.index)}
      <section class="pad-card" class:virtual={pad.isVirtual}>
        <div class="pad-head">
          <div>
            <h2>Slot {pad.index}: {pad.id}</h2>
            <p class="meta">
              mapping: <code>{pad.mapping}</code> · connected: <code>{String(pad.connected)}</code> ·
              timestamp: <code>{pad.timestamp.toFixed(1)}</code>
            </p>
          </div>
          {#if pad.isVirtual}<span class="badge">Virtual</span>{:else}<span class="badge">Physical</span>{/if}
        </div>

        <div class="sticks">
          {#each [{ label: "Left stick (axes 0, 1)", x: pad.axes[0] ?? 0, y: pad.axes[1] ?? 0 }, { label: "Right stick (axes 2, 3)", x: pad.axes[2] ?? 0, y: pad.axes[3] ?? 0 }] as stick (stick.label)}
            <div class="stick">
              <div class="stick-well">
                <div
                  class="stick-dot"
                  style:transform={`translate(${stick.x * 28}px, ${stick.y * 28}px)`}
                ></div>
              </div>
              <div>
                <strong>{stick.label}</strong>
                <div class="coords">x: {stick.x.toFixed(3)}, y: {stick.y.toFixed(3)}</div>
                <div class="coords">|v|: {Math.hypot(stick.x, stick.y).toFixed(3)}</div>
              </div>
            </div>
          {/each}
        </div>

        <div class="buttons-grid">
          {#each BUTTON_NAMES as label, i (label)}
            {@const btn = pad.buttons[i] ?? { pressed: false, value: 0 }}
            {@const action = BUTTON_ACTIONS[i]}
            <div class="btn-cell" class:active={btn.pressed}>
              <span class="btn-name">{label}</span>
              <span class="btn-val">
                {btn.pressed ? `1 (${btn.value})` : "0"}
                {#if action && keymap.bindings[action]}
                  · <kbd>{formatKeyCode(keymap.bindings[action])}</kbd>
                {/if}
              </span>
            </div>
          {/each}
        </div>
      </section>
    {/each}
  {/if}
</main>

<style>
  .demo-stream {
    height: 100%;
    overflow: auto;
    padding: 24px 32px 40px;
    background: var(--bg);
    color: var(--text);
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: flex-end;
    gap: 16px;
    flex-wrap: wrap;
  }
  .eyebrow {
    margin: 0 0 4px;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--green-bright);
    font-weight: 600;
  }
  h1 {
    margin: 0;
    font-size: 24px;
  }
  .sub {
    margin: 4px 0 0;
    color: var(--muted);
  }
  .head-actions {
    display: flex;
    gap: 8px;
  }
  .status-bar {
    display: flex;
    align-items: center;
    gap: 16px;
    flex-wrap: wrap;
    padding: 10px 14px;
    border-radius: var(--radius);
    background: var(--surface);
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 4px 10px;
    border-radius: var(--radius);
    background: var(--raised);
    font-weight: 600;
    font-size: 13px;
  }
  .pill.on {
    background: var(--green);
    color: #fff;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
  }
  .meta {
    color: var(--muted);
    font-size: 12px;
  }
  .probe {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    font-size: 13px;
    color: var(--muted);
  }
  .probe input {
    height: 32px;
    padding: 0 10px;
    border-radius: var(--radius);
    border: 1px solid var(--line-strong);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    min-width: 240px;
  }
  .empty-box,
  .pad-card {
    padding: 16px;
    border-radius: var(--radius);
    background: var(--surface);
  }
  .pad-card.virtual {
    outline: 2px solid var(--green);
  }
  .pad-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
    margin-bottom: 14px;
  }
  h2 {
    margin: 0;
    font-size: 16px;
  }
  .badge {
    padding: 2px 8px;
    border-radius: var(--radius);
    background: var(--raised);
    font-size: 12px;
    font-weight: 600;
  }
  .sticks {
    display: flex;
    flex-wrap: wrap;
    gap: 24px;
    margin-bottom: 16px;
  }
  .stick {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 10px 14px;
    border-radius: var(--radius);
    background: var(--raised);
  }
  .stick-well {
    width: 76px;
    height: 76px;
    border-radius: 50%;
    border: 2px solid var(--line-strong);
    background: var(--bg);
    display: grid;
    place-items: center;
  }
  .stick-dot {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--green-bright);
  }
  .coords {
    font-size: 12px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .buttons-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: 8px;
  }
  .btn-cell {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 8px 10px;
    border-radius: var(--radius);
    background: var(--raised);
    font-size: 12px;
  }
  .btn-cell.active {
    background: var(--green);
    color: #fff;
  }
  .btn-name {
    font-weight: 600;
  }
  .btn-val {
    color: var(--muted);
  }
  .btn-cell.active .btn-val {
    color: #fff;
  }
  kbd {
    padding: 1px 5px;
    border-radius: var(--radius);
    background: var(--bg);
    border: 1px solid var(--line-strong);
    font: inherit;
    font-size: 11px;
  }
</style>
