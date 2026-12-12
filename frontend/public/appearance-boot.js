/*
 * Appearance pre-paint resolver (#6639 mode, #6647 palette).
 *
 * Loaded as a synchronous same-origin script from index.html so the deployed
 * static CSP (`script-src 'self'`) can execute it before first paint. Mirrors
 * frontend/src/appearance.ts: read-only, versioned preference first, then an
 * identified legacy dark choice, then System. Missing or unknown palette IDs
 * keep the stored mode and resolve the stable default palette. Loads never
 * write storage.
 */
(function () {
  var VERSIONED_KEY = 'comic-pile-appearance:v1';
  var LEGACY_KEY = 'comic-pile-theme';
  var LEGACY_DARK_IDS = ['classic', 'ink-gold', 'command-center'];
  var DEFAULT_PALETTE = 'night-shift';
  var PALETTES = ['night-shift', 'monokai-pro'];

  function isMode(value) {
    return value === 'system' || value === 'light' || value === 'dark';
  }

  function isPalette(value) {
    return PALETTES.indexOf(value) !== -1;
  }

  function readVersionedPreference() {
    try {
      var raw = window.localStorage.getItem(VERSIONED_KEY);
      if (raw === null) return null;
      var parsed = JSON.parse(raw);
      if (
        parsed instanceof Object &&
        !Array.isArray(parsed) &&
        parsed.version === 1 &&
        isMode(parsed.mode)
      ) {
        return {
          mode: parsed.mode,
          palette: isPalette(parsed.palette) ? parsed.palette : DEFAULT_PALETTE,
        };
      }
    } catch {
      // Corrupt JSON is not a stored preference; the legacy check still runs.
      return null;
    }
    return null;
  }

  function readLegacyDarkPreference() {
    try {
      var legacy = window.localStorage.getItem(LEGACY_KEY);
      if (LEGACY_DARK_IDS.indexOf(legacy) !== -1) {
        return { mode: 'dark', palette: DEFAULT_PALETTE };
      }
    } catch {
      return null;
    }
    return null;
  }

  function resolvePreference() {
    return readVersionedPreference() || readLegacyDarkPreference() || {
      mode: 'system',
      palette: DEFAULT_PALETTE,
    };
  }

  var preference = resolvePreference();
  var prefersDark = false;
  try {
    prefersDark = window.matchMedia('(prefers-color-scheme: dark)').matches;
  } catch {
    prefersDark = false;
  }
  var resolved = preference.mode === 'system' ? (prefersDark ? 'dark' : 'light') : preference.mode;
  document.documentElement.setAttribute('data-appearance-preference', preference.mode);
  document.documentElement.setAttribute('data-appearance-mode', resolved);
  document.documentElement.setAttribute('data-appearance-palette', preference.palette);
  document.documentElement.style.colorScheme = resolved;
})();
