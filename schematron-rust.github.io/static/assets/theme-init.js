// Loaded synchronously from src/app.html, before any stylesheet. A file, not
// an inline script, so the Content Security Policy (vite.config.ts) can stay
// script-src 'self' with no hash to keep in step with this text.
//
// Set data-theme on <html> before any stylesheet loads. Both theme
// files are always linked from app.html and each scopes its rules to
// :root[data-theme="…"] (see static/assets/themes/*.css), so without
// this attribute neither theme's custom properties apply at all.
// app.html sets "light" for a browser that runs no scripts; this
// replaces it before first paint, so there is no flash of the wrong theme. Wrapped in try/catch: a private window or disabled
// storage must still render a themed page, just always light.
(function () {
  var theme = 'light';
  try {
    theme =
      localStorage.getItem('schematron-theme') ||
      (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
  } catch (e) {}
  document.documentElement.setAttribute('data-theme', theme);
})();
