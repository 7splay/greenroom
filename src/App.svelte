<script lang="ts">
  import { demoMode } from "./lib/api";
  import { archive } from "./lib/archive.svelte";
  import { autoRefresh } from "./lib/auto-refresh";
  import { updates } from "./lib/updates.svelte";
  import { onMount, untrack } from "svelte";
  import Banners from "./components/Banners.svelte";
  import ConfirmDialog from "./components/ConfirmDialog.svelte";
  import Logo from "./components/Logo.svelte";
  import Rail from "./components/Rail.svelte";
  import { handlePadSelect, watchGamepads } from "./lib/gamepad";
  import { keymap } from "./lib/keymap.svelte";
  import { isTextField, moveFocus, type Direction } from "./lib/nav";
  import { app, SECTIONS } from "./lib/state.svelte";
  import { games } from "./lib/games.svelte";
  import Captures from "./pages/Captures.svelte";
  import Consoles from "./pages/Consoles.svelte";
  import Games from "./pages/Games.svelte";
  import Settings from "./pages/Settings.svelte";
  import SignIn from "./pages/SignIn.svelte";
  import StreamDemo from "./pages/StreamDemo.svelte";

  const params = new URLSearchParams(globalThis.location?.search ?? "");
  const streamDemoMode = params.get("streamDemo") === "1";
  const streamDemoName = params.get("name") || "Xbox";
  let inlineStreamDemo = $state<{ consoleId: string; name: string } | null>(null);

  const ARROWS: Record<string, Direction> = {
    ArrowUp: "up",
    ArrowDown: "down",
    ArrowLeft: "left",
    ArrowRight: "right",
  };

  function cycleSection(step: number) {
    const index = SECTIONS.indexOf(app.section);
    app.go(SECTIONS[(index + step + SECTIONS.length) % SECTIONS.length]!);
  }

  function onKeydown(event: KeyboardEvent) {
    if (streamDemoMode || inlineStreamDemo) return;
    const mod = event.metaKey || event.ctrlKey;
    const field = isTextField(event.target);
    if (
      app.inputCapture &&
      !app.confirmation &&
      !mod &&
      !field &&
      event.key !== "Escape" &&
      event.code !== "Escape"
    ) {
      if (
        app.inputCapture({
          source: "key",
          code: event.code,
          key: event.key,
          repeat: event.repeat,
        })
      ) {
        event.preventDefault();
        return;
      }
    }
    if (event.key === "Escape" || (mod && event.key === "[") || (event.altKey && event.key === "ArrowLeft")) {
      if (app.back()) event.preventDefault();
      else if (field) (event.target as HTMLElement).blur();
      return;
    }
    if (event.key === "Backspace" && !field) {
      if (app.back()) event.preventDefault();
      return;
    }
    if (mod && /^[1-4]$/.test(event.key) && app.account) {
      app.go(SECTIONS[Number(event.key) - 1]!);
      event.preventDefault();
      return;
    }
    if (mod && event.key.toLowerCase() === "f") {
      window.dispatchEvent(new CustomEvent("app:search"));
      event.preventDefault();
      return;
    }
    if (mod && event.key.toLowerCase() === "r") {
      window.dispatchEvent(new CustomEvent("app:refresh"));
      event.preventDefault();
      return;
    }
    const direction = ARROWS[event.key];
    if (direction && !field && !event.defaultPrevented && !mod && !event.altKey) {
      if (moveFocus(direction)) event.preventDefault();
    }
  }

  $effect(() => {
    if (app.account) untrack(() => void archive.init());
  });

  onMount(() => {
    if (streamDemoMode) return;
    void app.restore();
    const stopProfile = autoRefresh(300_000, () => {
      if (app.account) void app.loadProfile();
    });
    if (updates.enabled) void updates.refresh(true);
    void keymap.load();
    const onStreamDemo = (event: Event) => {
      const detail = (event as CustomEvent<{ consoleId: string; name: string }>).detail;
      if (detail) inlineStreamDemo = detail;
    };
    window.addEventListener("greenroom:stream-demo", onStreamDemo);
    const unwatch = watchGamepads((action) => {
      if (!app.confirmation && app.inputCapture?.({ source: "pad", action })) return;
      const focused = document.activeElement as HTMLElement | null;
      if (focused instanceof HTMLSelectElement && handlePadSelect(focused, action)) return;
      if ("move" in action) {
        moveFocus(action.move);
        return;
      }
      switch (action.press) {
        case "a":
          if (focused && focused !== document.body) focused.click();
          else moveFocus("down");
          break;
        case "b":
          app.back();
          break;
        case "lb":
          if (app.account) cycleSection(-1);
          break;
        case "rb":
          if (app.account) cycleSection(1);
          break;
        case "start":
          window.dispatchEvent(new CustomEvent("app:refresh"));
          break;
      }
    });
    return () => {
      window.removeEventListener("greenroom:stream-demo", onStreamDemo);
      stopProfile();
      unwatch();
    };
  });
</script>

<svelte:window onkeydown={onKeydown} />

{#if streamDemoMode}
  <StreamDemo consoleName={streamDemoName} />
{:else if inlineStreamDemo}
  <StreamDemo consoleName={inlineStreamDemo.name} onclose={() => (inlineStreamDemo = null)} />
{:else}
  <div class="shell" class:signed-out={!app.account}>
    {#if app.account}
      <Rail />
    {/if}
    <main>
      <Banners />
      {#if demoMode && app.account}<div class="demo">
          Browser demo · Sample data only · Console actions and downloads are simulated
        </div>{/if}
      {#if !app.ready}
        <div class="loading">
          <Logo size={56} />
          <div class="spinner"></div>
        </div>
      {:else if !app.account}
        <SignIn />
      {:else if app.section === "captures"}
        <Captures ongame={(c) => games.openFromCapture(c.titleId, c.titleName)} />
      {:else if app.section === "games"}
        <Games />
      {:else if app.section === "consoles"}
        <Consoles />
      {:else}
        <Settings />
      {/if}
    </main>
  </div>

  {#if app.confirmation}
    {#key app.confirmation}<ConfirmDialog request={app.confirmation} />{/key}
  {/if}
{/if}

<style>
  .demo {
    background: var(--surface);
    color: var(--muted);
    padding: 6px var(--gutter);
    font-size: 13px;
  }
  .shell {
    position: relative;
    height: 100%;
    padding-left: var(--rail);
    background: var(--bg);
  }
  .shell.signed-out {
    padding-left: 0;
  }
  .loading {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 28px;
  }
  main {
    position: relative;
    height: 100%;
    overflow: auto;
    display: flex;
    flex-direction: column;
  }
</style>
