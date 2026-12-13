(function () {
  if (window !== window.top) return;
  if (window.__greenroomVirtualController) return;

  const VIRTUAL_ID = "Greenroom Virtual Controller (STANDARD GAMEPAD)";
  const BUTTON_ACTIONS = [
    "a",
    "b",
    "x",
    "y",
    "lb",
    "rb",
    "lt",
    "rt",
    "view",
    "menu",
    "lsClick",
    "rsClick",
    "dpadUp",
    "dpadDown",
    "dpadLeft",
    "dpadRight",
    "nexus",
  ];
  const KEY_LABELS = {
    Space: "Space",
    ShiftLeft: "Left Shift",
    ShiftRight: "Right Shift",
    ControlLeft: "Left Ctrl",
    ControlRight: "Right Ctrl",
    AltLeft: "Left Alt",
    AltRight: "Right Alt",
    MetaLeft: "Left Cmd",
    MetaRight: "Right Cmd",
    ArrowUp: "↑",
    ArrowDown: "↓",
    ArrowLeft: "←",
    ArrowRight: "→",
    Semicolon: ";",
    BracketLeft: "[",
    BracketRight: "]",
  };

  let bindings = __BINDINGS_JSON__ || {};
  let enabled = false;
  let badgeHidden = false;
  let lastTimestamp = 0;
  let activeSlot = 0;
  const held = new Set();

  function nextTimestamp() {
    const now = performance.now();
    lastTimestamp = Math.max(lastTimestamp + 0.001, now);
    return lastTimestamp;
  }

  function labelFor(code) {
    if (!code) return "Unbound";
    if (KEY_LABELS[code]) return KEY_LABELS[code];
    if (code.startsWith("Key") && code.length === 4) return code.slice(3);
    if (code.startsWith("Digit") && code.length === 6) return code.slice(5);
    return code;
  }

  function isTextField(event) {
    const target =
      (typeof event.composedPath === "function" ? event.composedPath()[0] : null) || event.target;
    if (!(target instanceof HTMLElement)) return false;
    if (target.isContentEditable) return true;
    if (target.tagName === "TEXTAREA" || target.tagName === "SELECT") return true;
    if (target.tagName === "INPUT") {
      const t = (target.type || "").toLowerCase();
      return t !== "checkbox" && t !== "radio" && t !== "button" && t !== "range";
    }
    return false;
  }

  function hasUnboundSystemModifier(event) {
    if (event.metaKey && !event.code.startsWith("Meta")) return true;
    if (
      event.ctrlKey &&
      !event.code.startsWith("Control") &&
      !held.has("ControlLeft") &&
      !held.has("ControlRight")
    ) {
      return true;
    }
    if (event.altKey && !event.code.startsWith("Alt") && !held.has("AltLeft") && !held.has("AltRight")) {
      return true;
    }
    return false;
  }

  function isHeld(action) {
    const code = bindings[action];
    return !!code && held.has(code);
  }

  function normalizeStick(x, y) {
    if (x === 0 && y === 0) return [0, 0];
    const mag = Math.hypot(x, y);
    return mag <= 1 ? [x, y] : [x / mag, y / mag];
  }

  function buildSnapshot(slot) {
    const lxRaw = (isHeld("lsRight") ? 1 : 0) - (isHeld("lsLeft") ? 1 : 0);
    const lyRaw = (isHeld("lsDown") ? 1 : 0) - (isHeld("lsUp") ? 1 : 0);
    const rxRaw = (isHeld("rsRight") ? 1 : 0) - (isHeld("rsLeft") ? 1 : 0);
    const ryRaw = (isHeld("rsDown") ? 1 : 0) - (isHeld("rsUp") ? 1 : 0);
    const [lx, ly] = normalizeStick(lxRaw, lyRaw);
    const [rx, ry] = normalizeStick(rxRaw, ryRaw);

    const buttons = BUTTON_ACTIONS.map(function (action) {
      const pressed = isHeld(action);
      return { pressed: pressed, touched: pressed, value: pressed ? 1 : 0 };
    });

    return {
      id: VIRTUAL_ID,
      index: slot,
      connected: true,
      mapping: "standard",
      timestamp: nextTimestamp(),
      axes: [lx, ly, rx, ry],
      buttons: buttons,
      vibrationActuator: null,
      hapticActuators: [],
    };
  }

  function isMappedCode(code) {
    if (!code || code === "Escape") return false;
    for (const action of Object.keys(bindings)) {
      if (action !== "toggle" && action !== "badge" && bindings[action] === code) return true;
    }
    return false;
  }

  function dispatchGamepadEvent(type, gamepad) {
    const ev = new Event(type);
    Object.defineProperty(ev, "gamepad", { value: gamepad });
    window.dispatchEvent(ev);
  }

  const nativeGetGamepads =
    typeof navigator.getGamepads === "function" ? navigator.getGamepads.bind(navigator) : null;

  function patchedGetGamepads() {
    const native = nativeGetGamepads ? Array.from(nativeGetGamepads() || []) : [];
    if (!enabled) return native;
    let slot = native.findIndex(function (p) {
      return !p || p.connected === false;
    });
    if (slot === -1) {
      slot = native.length;
      native.push(null);
    }
    activeSlot = slot;
    native[slot] = buildSnapshot(slot);
    return native;
  }

  try {
    Object.defineProperty(Navigator.prototype, "getGamepads", {
      configurable: true,
      value: patchedGetGamepads,
    });
  } catch {
    try {
      Object.defineProperty(navigator, "getGamepads", {
        configurable: true,
        value: patchedGetGamepads,
      });
    } catch {
      // Ignore if navigator.getGamepads cannot be redefined.
    }
  }

  let pillButton = null;
  let indicatorHost = null;

  // Only the fullscreen element's subtree is rendered in fullscreen, so the indicator follows it.
  function placeIndicator() {
    if (!indicatorHost) return;
    const fs = document.fullscreenElement || document.webkitFullscreenElement;
    const parent = fs && !(fs instanceof HTMLMediaElement) ? fs : document.documentElement;
    if (parent && indicatorHost.parentNode !== parent) parent.appendChild(indicatorHost);
  }

  function updateIndicator() {
    if (!pillButton) return;
    if (!enabled || badgeHidden) {
      pillButton.style.display = "none";
      return;
    }
    pillButton.textContent =
      "Controller ON · " +
      labelFor(bindings.toggle) +
      " to disable" +
      (bindings.badge ? " · " + labelFor(bindings.badge) + " to hide" : "");
    pillButton.style.display = "inline-flex";
  }

  function ensureIndicator() {
    if (pillButton || !document.documentElement) return;
    const host = document.createElement("div");
    host.setAttribute("data-greenroom-indicator", "1");
    const shadow = host.attachShadow({ mode: "closed" });
    const style = document.createElement("style");
    style.textContent = "button:focus-visible{outline:3px solid #ffffff;outline-offset:2px;}";
    shadow.appendChild(style);
    const btn = document.createElement("button");
    btn.type = "button";
    btn.title = "Click or press toggle key to turn keyboard controller off";
    btn.style.cssText = [
      "position:fixed",
      "top:12px",
      "right:12px",
      "z-index:2147483647",
      "display:none",
      "align-items:center",
      "gap:6px",
      "padding:6px 10px",
      "border:0",
      "border-radius:4px",
      "background:#107c10",
      "color:#ffffff",
      'font:600 12px/1.2 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif',
      "cursor:pointer",
      "opacity:0.92",
    ].join(";");
    btn.addEventListener("click", function () {
      setEnabled(false);
    });
    shadow.appendChild(btn);
    indicatorHost = host;
    pillButton = btn;
    placeIndicator();
    updateIndicator();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", ensureIndicator, { once: true });
  } else {
    ensureIndicator();
  }

  function releaseAll() {
    held.clear();
  }

  function setEnabled(next) {
    if (enabled === next) return;
    enabled = !!next;
    ensureIndicator();
    if (enabled) {
      const native = nativeGetGamepads ? Array.from(nativeGetGamepads() || []) : [];
      const free = native.findIndex(function (p) {
        return !p || p.connected === false;
      });
      activeSlot = free === -1 ? native.length : free;
      dispatchGamepadEvent("gamepadconnected", buildSnapshot(activeSlot));
    } else {
      releaseAll();
      const offPad = buildSnapshot(activeSlot);
      offPad.connected = false;
      dispatchGamepadEvent("gamepaddisconnected", offPad);
    }
    updateIndicator();
  }

  function onKeyEvent(event) {
    if (event.code === "Escape" || event.key === "Escape") return;

    // Always release held keys on keyup so a modifier or focus shift can never leave one stuck.
    if (event.type === "keyup" && held.has(event.code)) {
      held.delete(event.code);
      if (enabled) {
        event.preventDefault();
        event.stopImmediatePropagation();
      }
      return;
    }

    if (isTextField(event)) return;

    const toggleCode = bindings.toggle;
    if (toggleCode && event.code === toggleCode && !event.metaKey && !event.ctrlKey && !event.altKey) {
      if (event.type === "keydown" && !event.repeat) {
        event.preventDefault();
        event.stopImmediatePropagation();
        setEnabled(!enabled);
      } else if (enabled) {
        event.preventDefault();
        event.stopImmediatePropagation();
      }
      return;
    }

    if (!enabled) return;
    if (hasUnboundSystemModifier(event)) return;

    if (bindings.badge && event.code === bindings.badge) {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.type === "keydown" && !event.repeat) {
        badgeHidden = !badgeHidden;
        updateIndicator();
      }
      return;
    }

    if (!isMappedCode(event.code)) return;

    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.type === "keydown") {
      if (!event.repeat) held.add(event.code);
    } else if (event.type === "keyup") {
      held.delete(event.code);
    }
  }

  window.addEventListener("keydown", onKeyEvent, true);
  window.addEventListener("keyup", onKeyEvent, true);
  window.addEventListener("keypress", onKeyEvent, true);
  window.addEventListener("blur", releaseAll);
  window.addEventListener("pagehide", releaseAll);
  document.addEventListener("visibilitychange", function () {
    if (document.hidden) releaseAll();
  });
  document.addEventListener("fullscreenchange", placeIndicator);
  document.addEventListener("webkitfullscreenchange", placeIndicator);

  window.__greenroomUpdateKeymap = function (nextBindings) {
    if (nextBindings && typeof nextBindings === "object") {
      bindings = nextBindings;
      releaseAll();
      updateIndicator();
    }
  };

  window.__greenroomVirtualController = {
    isEnabled: function () {
      return enabled;
    },
    setEnabled: setEnabled,
    toggle: function () {
      setEnabled(!enabled);
    },
  };
})();
