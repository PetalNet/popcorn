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
      endpointResp: "200 OK · text/event-stream\n1:1 binding -> home-pc / RTX 4090",
      readout:
        "Your friend’s editor sends requests to the model on your idle PC over an encrypted connection.",
    },
    wake: {
      hostBadge: { text: "Auto · Back at desk", cls: "pill-neutral" },
      vramText: "0.0 / 24.0 GB",
      vramScale: 0,
      vramColor: "var(--muted)",
      gameScale: 0,
      gameOpacity: 0,
      procName: "llama-server",
      procState: { text: "Model unloaded", cls: "pill-neutral" },
      guardState: { text: "Keyboard active", cls: "pill-neutral" },
      flow: "stopped",
      linkBadge: "Sharing paused",
      linkMeta: "Desktop in use\nNo new requests",
      peerBadge: { text: "Reply finished", cls: "pill-ok" },
      endpointResp: "200 OK · stream complete\nWaiting for the computer to go idle",
      readout:
        "When you resume typing, Auto mode stops taking new requests. Here the reply finishes within the 15-second grace period and Popcorn unloads the model.",
    },
    gaming: {
      hostBadge: { text: "Fullscreen Game", cls: "pill-amber" },
      vramText: "0.0 / 24.0 GB",
      vramScale: 0,
      vramColor: "var(--amber)",
      gameScale: 0.72,
      gameOpacity: 0.9,
      procName: "llama-server",
      procState: { text: "Model unloaded", cls: "pill-amber" },
      guardState: { text: "Fullscreen detected locally", cls: "pill-amber" },
      flow: "stopped",
      linkBadge: "Admission closed",
      linkMeta: "Local OS probe wins\nVRAM freed for your game",
      peerBadge: { text: "Interrupted", cls: "pill-amber" },
      endpointResp: "status: \"interrupted\" (partial output preserved)\nYour coding agent decides what to do next",
      readout:
        "Popcorn stops the model immediately when it detects a fullscreen game. The green bar shows the game’s memory use. Your friend sees that the request was interrupted.",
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
        "Stop Now unloads the model immediately. You can pause sharing from the desktop tray or your paired Android phone.",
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
  // Even on a phone, start with the computer that runs the models.
  const mobile = /Android|iPhone|iPad|iPod/i.test(ua + " " + platform) ||
    (/Mac/i.test(platform) && navigator.maxTouchPoints > 1);
  if (mobile) {
    const link = document.querySelector(".hero-note a");
    const url = "https://petalnet.github.io/popcorn/#download";
    link.href = url;
    link.textContent = "Desktop link";
    if (navigator.clipboard?.writeText) {
      const copy = document.createElement("button");
      copy.type = "button";
      copy.className = "copy-desktop";
      copy.textContent = "Copy desktop link";
      copy.setAttribute("aria-live", "polite");
      copy.addEventListener("click", async () => {
        try {
          await navigator.clipboard.writeText(url);
          copy.textContent = "Link copied";
          window.setTimeout(() => { copy.textContent = "Copy desktop link"; }, 1800);
        } catch {
          link.textContent = "Hold to copy link";
          copy.replaceWith(link);
        }
      });
      link.replaceWith(copy);
    }
  } else if (/Mac/i.test(platform) || /Macintosh/i.test(ua)) osKey = "macos";
  else if (/Win/i.test(platform) || /Windows/i.test(ua)) osKey = "windows";
  else if (/Linux/i.test(platform) || /Linux/i.test(ua)) osKey = "linux";

  if (osKey) {
    const card = document.querySelector(`[data-os="${osKey}"]`);
    if (card) {
      card.classList.add("is-recommended");
      const primary = document.querySelector(".hero .btn-primary");
      const name = card.querySelector("h3").textContent;
      primary.textContent = "Download for " + name + " ↓";
      // Keep architecture choices and first-run instructions visible.
      card.id = "download-" + osKey;
      primary.href = "#" + card.id;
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
