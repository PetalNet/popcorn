// Run against the checkout by default, or set SITE_URL for a post-deploy check.
const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const { pathToFileURL } = require("node:url");

// Paint ancestor backgrounds in order so translucent status badges are
// measured against the actual card color in both themes.
function contrast(el) {
  const ctx = document.createElement("canvas").getContext("2d");
  function paint(color) {
    ctx.fillStyle = color;
    ctx.fillRect(0, 0, 1, 1);
    const [r, g, b] = Array.from(
      ctx.getImageData(0, 0, 1, 1).data, byte => {
        const c = byte / 255;
        return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
      });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  }
  const layers = [];
  for (let node = el; node; node = node.parentElement) {
    layers.unshift(getComputedStyle(node).backgroundColor);
  }
  const bg = layers.map(paint).at(-1);
  const fg = paint(getComputedStyle(el).color);
  return (Math.max(bg, fg) + 0.05) / (Math.min(bg, fg) + 0.05);
}

(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  try {
    for (const [platform, widths] of [
      ["Android", [320, 360, 390, 412, 540, 768]],
      ["Win32", [861, 1024, 1280, 1440, 1920]],
      ["iPhone", [375, 430]],
      ["MacIntel", [1280]],
    ]) {
      const mobile = platform === "Android" || platform === "iPhone";
      const page = await browser.newPage({
        colorScheme: "light", isMobile: mobile, hasTouch: mobile, userAgent: platform,
        reducedMotion: "reduce", viewport: { width: widths[0], height: 850 },
      });
      const errors = [];
      page.on("pageerror", e => errors.push(e.message));
      await page.addInitScript(platform => {
        Object.defineProperty(navigator, "clipboard", { value: {
          writeText: async text => { window.copied = text; },
        } });
        Object.defineProperty(navigator, "platform", { value: platform });
        Object.defineProperty(navigator, "userAgentData", { value: undefined });
      }, platform);
      await page.goto(process.env.SITE_URL || pathToFileURL("site/index.html").href);
      await page.evaluate(() => document.fonts.ready);
      const target = await page.locator(".hero .btn-primary").getAttribute("href");
      assert.equal(target, { Android: "#download", Win32: "#download-windows",
        iPhone: "#download", MacIntel: "#download-macos" }[platform]);
      assert.equal(await page.locator(target).count(), 1);
      if (mobile) {
        assert.match(await page.locator(".hero .btn-primary").innerText(), /computer/i);
        assert.equal(await page.locator(".is-recommended").count(), 0);
        await page.locator(".copy-desktop").click();
        assert.equal(await page.evaluate(() => window.copied), "https://petalnet.github.io/popcorn/#download");
      }
      assert.deepEqual(await page.locator(".dl-grid .dl-card").evaluateAll(
        cards => cards.map(c => c.dataset.os)), ["macos", "windows", "linux"]);
      assert.equal(await page.locator('#android a[href$=".apk"]').count(), 1);
      assert(await page.locator("#android").evaluate(card =>
        card.getBoundingClientRect().top >= document.querySelector(".dl-grid").getBoundingClientRect().bottom));
      assert(await page.locator(".hero-art").evaluate(img => img.naturalWidth > 0));
      for (const width of widths) {
        await page.setViewportSize({ width, height: 850 });
        for (const theme of ["light", "dark"]) {
          if (theme === "dark") await page.locator("#theme-toggle").click();
          if (width === widths[0]) {
            const skip = page.locator(".skip-link");
            await skip.focus();
            assert(await skip.evaluate(contrast) >= 4.5, theme + " skip link contrast");
          }
          for (const scenario of ["sharing", "wake", "gaming", "stop", "quiet"]) {
            const button = page.locator('[data-scenario="' + scenario + '"]');
            await button.click();
            assert.equal(await button.getAttribute("aria-pressed"), "true");
            if (width === widths[0]) {
              for (const pill of await page.locator(".diagram-shell .pill").all()) {
                const ratio = await pill.evaluate(contrast);
                assert(ratio >= 4.5, [theme, scenario, await pill.textContent(), ratio].join(" "));
              }
            }
            const overflow = await page.evaluate(() => {
              const failures = [];
              for (const el of document.querySelectorAll("html, body, body *")) {
                if (el.clientWidth && el.scrollWidth > el.clientWidth + 1 &&
                    !el.matches(".pipe-line")) {
                  failures.push(el.id || el.className || el.tagName);
                }
              }
              return failures;
            });
            assert.deepEqual(overflow, [], [platform, width, theme, scenario, ...overflow].join(" "));
          }
          if (theme === "dark") await page.locator("#theme-toggle").click();
        }
      }
      assert.deepEqual(errors, []);
      await page.close();
      console.log(platform, widths, "passed both themes and all five scenarios");
    }
  } finally {
    await browser.close();
  }
})();
