// Run against the checkout by default, or set SITE_URL for a post-deploy check.
const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const { pathToFileURL } = require("node:url");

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
        isMobile: mobile, hasTouch: mobile, userAgent: platform,
        reducedMotion: "reduce", viewport: { width: widths[0], height: 850 },
      });
      const errors = [];
      page.on("pageerror", e => errors.push(e.message));
      await page.addInitScript(platform => {
        Object.defineProperty(navigator, "platform", { value: platform });
        Object.defineProperty(navigator, "userAgentData", { value: undefined });
      }, platform);
      await page.goto(process.env.SITE_URL || pathToFileURL("site/index.html").href);
      await page.evaluate(() => document.fonts.ready);
      const target = await page.locator(".hero .btn-primary").getAttribute("href");
      assert.equal(target, { Android: "#download-android", Win32: "#download-windows",
        iPhone: "#download", MacIntel: "#download-macos" }[platform]);
      assert.equal(await page.locator(target).count(), 1);
      assert(await page.locator(".hero-art").evaluate(img => img.naturalWidth > 0));
      for (const width of widths) {
        await page.setViewportSize({ width, height: 850 });
        for (const theme of ["light", "dark"]) {
          if (theme === "dark") await page.locator("#theme-toggle").click();
          for (const scenario of ["sharing", "gaming", "stop", "quiet"]) {
            const button = page.locator('[data-scenario="' + scenario + '"]');
            await button.click();
            assert.equal(await button.getAttribute("aria-pressed"), "true");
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
      console.log(platform, widths, "passed both themes and all four scenarios");
    }
  } finally {
    await browser.close();
  }
})();
