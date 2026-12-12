/*
 * Appearance pre-paint resolver (#6639).
 *
 * Loaded as a synchronous same-origin script from index.html so the deployed
 * static CSP (`script-src 'self'`) can execute it before first paint. Mirrors
 * frontend/src/appearance.ts: read-only, versioned preference first, then an
 * identified legacy dark choice, then System. Loads never write storage.
 */
(function () {
  var VERSIONED_KEY = 'comic-pile-appearance:v1';
  var LEGACY_KEY = 'comic-pile-theme';
  var LEGACY_DARK_IDS = ['classic', 'ink-gold', 'command-center'];

  function readVersionedMode() {
    try {
      var raw = window.localStorage.getItem(VERSIONED_KEY);
      if (raw === null) return null;
      var parsed = JSON.parse(raw);
      if (
        parsed instanceof Object &&
        !Array.isArray(parsed) &&
        parsed.version === 1 &&
        (parsed.mode === 'system' || parsed.mode === 'light' || parsed.mode === 'dark')
      ) {
        return parsed.mode;
      }
    } catch (error) {
      // Corrupt JSON is not a stored mode; the legacy check still runs.
      return null;
    }
    return null;
  }

  function readLegacyDarkMode() {
    try {
      var legacy = window.localStorage.getItem(LEGACY_KEY);
      if (LEGACY_DARK_IDS.indexOf(legacy) !== -1) return 'dark';
    } catch (error) {
      return null;
    }
    return null;
  }

  function resolvePreference() {
    return readVersionedMode() || readLegacyDarkMode() || 'system';
  }

  var preference = resolvePreference();
  var prefersDark = false;
  try {
    prefersDark = window.matchMedia('(prefers-color-scheme: dark)').matches;
  } catch (error) {
    prefersDark = false;
  }
  var resolved = preference === 'system' ? (prefersDark ? 'dark' : 'light') : preference;
  document.documentElement.setAttribute('data-appearance-preference', preference);
  document.documentElement.setAttribute('data-appearance-mode', resolved);
  document.documentElement.style.colorScheme = resolved;
})();
