(() => {
  const SCENARIOS = {
    sharing: {
      hostBadge: { text: "Auto · Sharing", cls: "pill-ok" },
      vramText: "18.4 / 24.0 GB",
      vramScale: 0.766,
      vramColor: "var(--accent)",
      gameScale: 0,
      gameOpacity: 0,
      procName: "llama-server",
      procState: { text: "Resident · Qwen2.5-Coder-32B", cls: "pill-ok" },
      guardState: { text: "Desktop idle · 12m", cls: "pill-neutral" },
      flow: "active",
      linkBadge: "iroh QUIC · direct",
      linkMeta: "146-byte QR Invite\nX25519MLKEM768 + ML-DSA-65",
      peerBadge: { text: "Streaming · 48 tok/s", cls: "pill-ok" },
      endpointResp: "200 OK · text/event-stream\n1:1 binding -> gaming-rig / RTX 4090",
      readout:
        "While your PC is idle in Auto mode, your friend calls an explicit 1:1 loopback URL over direct encrypted QUIC. No VPN, no central server, and no hidden router.",
    },
    gaming: {
      hostBadge: { text: "Fullscreen Game", cls: "pill-amber" },
      vramText: "0.0 / 24.0 GB",
      vramScale: 0,
      vramColor: "var(--amber)",
      gameScale: 0.72,
      gameOpacity: 0.9,
      procName: "llama-server",
      procState: { text: "Reaped after 15s drain", cls: "pill-amber" },
      guardState: { text: "Fullscreen detected locally", cls: "pill-amber" },
      flow: "draining",
      linkBadge: "Admission closed",
      linkMeta: "Local OS probe wins\nVRAM freed for your game",
      peerBadge: { text: "Interrupted", cls: "pill-amber" },
      endpointResp: "status: \"interrupted\" (partial output preserved)\nZero silent rerouting — Harness decides next step",
      readout:
        "Launch a fullscreen game and Popcorn immediately stops new admissions, drains for up to 15 seconds, and reaps llama-server so your GPU has 100% of its VRAM back.",
    },
    stop: {
      hostBadge: { text: "Paused · Stop Now", cls: "pill-danger" },
      vramText: "0.0 / 24.0 GB",
      vramScale: 0,
      vramColor: "var(--danger)",
      gameScale: 0,
      gameOpacity: 0,
      procName: "llama-server",
      procState: { text: "Evicted immediately", cls: "pill-danger" },
      guardState: { text: "Manual pause active", cls: "pill-danger" },
      flow: "stopped",
      linkBadge: "Peer notified",
      linkMeta: "Triggered from tray\nor Android companion",
      peerBadge: { text: "Target Paused", cls: "pill-danger" },
      endpointResp: "503 Target paused by owner (stop_now)\nNo background retries or fallback",
      readout:
        "Hit Stop Now from the desktop tray or Android companion to kill the worker process tree immediately and drop VRAM usage to zero in under a second.",
    },
    quiet: {
      hostBadge: { text: "Quiet Hours", cls: "pill-neutral" },
      vramText: "0.0 / 24.0 GB",
      vramScale: 0,
      vramColor: "var(--muted)",
      gameScale: 0,
      gameOpacity: 0,
      procName: "llama-server",
      procState: { text: "Unloaded at 19:00", cls: "pill-neutral" },
      guardState: { text: "Mon–Fri · 19:00–23:30", cls: "pill-neutral" },
      flow: "stopped",
      linkBadge: "Forecast synced",
      linkMeta: "Next open: 23:30\nLong jobs held before boundary",
      peerBadge: { text: "Off-limits", cls: "pill-neutral" },
      endpointResp: "quiet_now: true · next_open_s: 16200\nCoding agents inspect availability before calling",
      readout:
        "During weekly Quiet Hours, your Node refuses long jobs ahead of the boundary, evicts resident weights at start time, and publishes an availability forecast so peers know when it reopens.",
    },
  };

  const shell = document.getElementById("diagram-shell");
  const buttons = Array.from(document.querySelectorAll("[data-scenario]"));
  const els = {
    hostBadge: document.getElementById("host-badge"),
    vramText: document.getElementById("vram-text"),
    vramFill: document.getElementById("vram-fill"),
    vramGame: document.getElementById("vram-game"),
    procState: document.getElementById("proc-state"),
    guardState: document.getElementById("guard-state"),
    linkBadge: document.getElementById("link-badge"),
    linkMeta: document.getElementById("link-meta"),
    peerBadge: document.getElementById("peer-badge"),
    endpointResp: document.getElementById("endpoint-resp"),
    readout: document.getElementById("diagram-readout"),
  };

  function setPill(el, data) {
    el.textContent = data.text;
    el.className = `pill ${data.cls}`;
  }

  function applyScenario(key) {
    const s = SCENARIOS[key];
    if (!s || !shell) return;
    shell.dataset.flow = s.flow;
    setPill(els.hostBadge, s.hostBadge);
    els.vramText.textContent = s.vramText;
    els.vramFill.style.transform = `scaleX(${s.vramScale})`;
    els.vramFill.style.backgroundColor = s.vramColor;
    els.vramGame.style.transform = `scaleX(${s.gameScale})`;
    els.vramGame.style.opacity = String(s.gameOpacity);
    setPill(els.procState, s.procState);
    setPill(els.guardState, s.guardState);
    els.linkBadge.textContent = s.linkBadge;
    els.linkMeta.textContent = s.linkMeta;
    setPill(els.peerBadge, s.peerBadge);
    els.endpointResp.textContent = s.endpointResp;
    els.readout.textContent = s.readout;

    for (const btn of buttons) {
      btn.setAttribute("aria-pressed", String(btn.dataset.scenario === key));
    }
  }

  for (const btn of buttons) {
    btn.addEventListener("click", () => applyScenario(btn.dataset.scenario));
  }
  applyScenario("sharing");

  // Pause CSS flow animation whenever the diagram scrolls out of view.
  if (shell && "IntersectionObserver" in window) {
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          shell.dataset.offscreen = entry.isIntersecting ? "false" : "true";
        }
      },
      { threshold: 0.05 }
    );
    observer.observe(shell);
  }

  // Highlight visitor OS card in Download section without hiding any platform.
  const ua = navigator.userAgent || "";
  const platform =
    (navigator.userAgentData && navigator.userAgentData.platform) ||
    navigator.platform ||
    "";
  let osKey = null;
  if (/Android/i.test(ua)) osKey = "android";
  else if (/Mac/i.test(platform) || /Macintosh/i.test(ua)) osKey = "macos";
  else if (/Win/i.test(platform) || /Windows/i.test(ua)) osKey = "windows";
  else if (/Linux/i.test(platform) || /Linux/i.test(ua)) osKey = "linux";

  if (osKey) {
    const card = document.querySelector(`[data-os="${osKey}"]`);
    if (card) {
      card.classList.add("is-recommended");
      const tag = card.querySelector(".os-tag");
      if (tag) {
        tag.textContent = "Detected";
        tag.className = "pill pill-ok os-tag";
      }
    }
  }

  // Copy F-Droid repo fingerprint button.
  const copyBtn = document.getElementById("copy-fp");
  if (copyBtn) {
    copyBtn.addEventListener("click", async () => {
      const fp = copyBtn.dataset.copy || "";
      try {
        await navigator.clipboard.writeText(fp);
        copyBtn.textContent = "Copied";
        window.setTimeout(() => {
          copyBtn.textContent = "Copy";
        }, 1600);
      } catch {
        copyBtn.textContent = "Select text";
      }
    });
  }

  // Theme toggle (defaults to system prefers-color-scheme).
  const themeBtn = document.getElementById("theme-toggle");
  const root = document.documentElement;
  const darkMedia = window.matchMedia("(prefers-color-scheme: dark)");

  function currentTheme() {
    const explicit = root.getAttribute("data-theme");
    if (explicit === "dark" || explicit === "light") return explicit;
    return darkMedia.matches ? "dark" : "light";
  }

  function renderThemeButton() {
    if (!themeBtn) return;
    const isDark = currentTheme() === "dark";
    themeBtn.textContent = isDark ? "Light" : "Dark";
    themeBtn.setAttribute(
      "aria-label",
      isDark ? "Switch to light theme" : "Switch to dark theme"
    );
  }

  if (themeBtn) {
    themeBtn.addEventListener("click", () => {
      const next = currentTheme() === "dark" ? "light" : "dark";
      root.setAttribute("data-theme", next);
      renderThemeButton();
    });
    darkMedia.addEventListener("change", renderThemeButton);
    renderThemeButton();
  }
})();
