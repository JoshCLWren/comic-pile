/*
 * Appearance pre-paint resolver (#6639 mode, #6647 palette, #6642 custom).
 *
 * Loaded as a synchronous same-origin script from index.html so the deployed
 * static CSP (`script-src 'self'`) can execute it before first paint. Mirrors
 * frontend/src/appearance.ts and frontend/src/customPalette.ts: read-only,
 * versioned preference first, then an identified legacy dark choice, then
 * System. Missing or unknown palette IDs keep the stored mode and resolve the
 * stable default palette. Malformed custom variants are dropped one at a time.
 * Loads never write storage.
 */
(function () {
  var VERSIONED_KEY = 'comic-pile-appearance:v1';
  var LEGACY_KEY = 'comic-pile-theme';
  var LEGACY_DARK_IDS = ['classic', 'ink-gold', 'command-center'];
  var DEFAULT_PALETTE = 'night-shift';
  var PALETTES = ['night-shift', 'newsprint'];
  var CUSTOM_ROLES = ['paper', 'ink', 'action', 'order'];
  var HEX_COLOR = /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i;
  var ACTION_TEXT_CANDIDATES = ['#111111', '#ffffff'];

  function isMode(value) {
    return value === 'system' || value === 'light' || value === 'dark';
  }

  function isPalette(value) {
    return PALETTES.indexOf(value) !== -1;
  }

  function parseHexColor(value) {
    var text = String(value === null || value === undefined ? '' : value).trim();
    if (!HEX_COLOR.test(text)) return null;
    var hex = text.slice(1).toLowerCase();
    if (hex.length === 3) {
      hex = hex.split('').map(function (character) { return character + character; }).join('');
    }
    return '#' + hex;
  }

  function readCustomVariant(candidate) {
    if (!(candidate instanceof Object) || Array.isArray(candidate)) return null;
    var variant = {};
    for (var index = 0; index < CUSTOM_ROLES.length; index += 1) {
      var role = CUSTOM_ROLES[index];
      var color = parseHexColor(candidate[role]);
      if (color === null) return null;
      variant[role] = color;
    }
    return variant;
  }

  function readCustomVariants(value) {
    if (!(value instanceof Object) || Array.isArray(value)) return null;
    var variants = {};
    var found = false;
    var modes = ['light', 'dark'];
    for (var index = 0; index < modes.length; index += 1) {
      var variant = readCustomVariant(value[modes[index]]);
      if (variant) {
        variants[modes[index]] = variant;
        found = true;
      }
    }
    return found ? variants : null;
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
          custom: readCustomVariants(parsed.custom),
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
        return { mode: 'dark', palette: DEFAULT_PALETTE, custom: null };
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
      custom: null,
    };
  }

  function channels(hex) {
    return [
      parseInt(hex.slice(1, 3), 16),
      parseInt(hex.slice(3, 5), 16),
      parseInt(hex.slice(5, 7), 16),
    ];
  }

  function mix(first, second, secondWeight) {
    var weight = Math.min(1, Math.max(0, secondWeight));
    var left = channels(first);
    var right = channels(second);
    var output = '#';
    for (var index = 0; index < 3; index += 1) {
      var value = Math.round(left[index] * (1 - weight) + right[index] * weight);
      output += ('0' + value.toString(16)).slice(-2);
    }
    return output;
  }

  function luminance(hex) {
    var linear = channels(hex).map(function (channel) {
      var value = channel / 255;
      return value <= 0.04045 ? value / 12.92 : Math.pow((value + 0.055) / 1.055, 2.4);
    });
    return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
  }

  function contrast(first, second) {
    var firstLuminance = luminance(first);
    var secondLuminance = luminance(second);
    var high = Math.max(firstLuminance, secondLuminance);
    var low = Math.min(firstLuminance, secondLuminance);
    return (high + 0.05) / (low + 0.05);
  }

  function readableActionText(action, actionHover) {
    var best = ACTION_TEXT_CANDIDATES[0];
    var bestScore = -1;
    for (var index = 0; index < ACTION_TEXT_CANDIDATES.length; index += 1) {
      var candidate = ACTION_TEXT_CANDIDATES[index];
      var score = Math.min(contrast(candidate, action), contrast(candidate, actionHover));
      if (score > bestScore) {
        best = candidate;
        bestScore = score;
      }
    }
    return best;
  }

  function deriveTokens(colors) {
    var paper = colors.paper;
    var ink = colors.ink;
    var action = colors.action;
    var order = colors.order;
    var actionHover = mix(action, ink, 0.12);
    return {
      '--theme-bg-page': paper,
      '--theme-bg-nav': mix(paper, ink, 0.06),
      '--theme-bg-panel': mix(paper, ink, 0.1),
      '--theme-bg-hover': mix(paper, ink, 0.17),
      '--theme-border': mix(paper, ink, 0.3),
      '--theme-text-primary': ink,
      '--theme-text-muted': mix(ink, paper, 0.28),
      '--theme-text-dim': mix(ink, paper, 0.4),
      '--theme-comic-accent': action,
      '--theme-continuity-accent': order,
      '--theme-personal-accent': mix(order, action, 0.5),
      '--theme-primary-action': action,
      '--theme-primary-action-hover': actionHover,
      '--theme-primary-action-text': readableActionText(action, actionHover),
      '--theme-focus-ring': action,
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

  var custom = preference.custom && preference.custom[resolved];
  if (custom) {
    var tokens = deriveTokens(custom);
    for (var token in tokens) {
      document.documentElement.style.setProperty(token, tokens[token]);
    }
    document.documentElement.setAttribute('data-appearance-custom', resolved);
  }
})();
