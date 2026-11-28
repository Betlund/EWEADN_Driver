/**
 * Inline SVG icon set (24×24, 1.7 stroke, currentColor). No icon fonts, no
 * network requests, no emoji. Markup strings here are trusted constants.
 */

const PATHS = {
  overview: `
    <rect x="3" y="3" width="7.5" height="7.5" rx="2"/>
    <rect x="13.5" y="3" width="7.5" height="7.5" rx="2"/>
    <rect x="3" y="13.5" width="7.5" height="7.5" rx="2"/>
    <rect x="13.5" y="13.5" width="7.5" height="7.5" rx="2"/>`,
  profiles: `
    <path d="m12 2.8 8.2 4.5-8.2 4.5-8.2-4.5L12 2.8Z"/>
    <path d="m3.8 12 8.2 4.5 8.2-4.5"/>
    <path d="m3.8 16.7 8.2 4.5 8.2-4.5"/>`,
  keyboard: `
    <rect x="2.2" y="6" width="19.6" height="12" rx="2.6"/>
    <path d="M5.8 9.7h.01M9.1 9.7h.01M12.4 9.7h.01M15.7 9.7h.01M19 9.7h.01"/>
    <path d="M5.8 13h.01M9.1 13h.01M12.4 13h.01M15.7 13h.01M19 13h.01"/>
    <path d="M8 16.3h8"/>`,
  sparkles: `
    <path d="m12 3 1.8 4.4L18.2 9.2l-4.4 1.8L12 15.4l-1.8-4.4L5.8 9.2l4.4-1.8L12 3Z"/>
    <path d="m18.4 15.6.9 2.2 2.2.9-2.2.9-.9 2.2-.9-2.2-2.2-.9 2.2-.9.9-2.2Z"/>`,
  gauge: `
    <path d="M4.4 19a9.2 9.2 0 1 1 15.2 0"/>
    <path d="m12 14.2 3.6-3.6"/>
    <circle cx="12" cy="14.2" r="1.6"/>
    <path d="M12 4.6v1.6M5.4 7.4l1.1 1.1M18.6 7.4l-1.1 1.1"/>`,
  sliders: `
    <path d="M4 7h10.4M18.6 7H20M4 17h1.4M9.6 17H20"/>
    <circle cx="16.5" cy="7" r="2.2"/>
    <circle cx="7.5" cy="17" r="2.2"/>`,
  battery: `
    <rect x="2.4" y="7.8" width="16.4" height="8.4" rx="2.2"/>
    <path d="M21.8 11v2"/>
    <rect x="5" y="10.4" width="11.2" height="3.2" rx="1" fill="currentColor" stroke="none"/>`,
  usb: `
    <path d="M12 20.5V5"/>
    <path d="m8.6 8.4 3.4-3.4 3.4 3.4"/>
    <path d="M12 13.4c-2.6 0-4.1-2.6-7.2-2.6"/>
    <circle cx="4.2" cy="10.8" r="1.6"/>
    <path d="M12 16.4c2.6 0 4.1-2.6 7.2-2.6"/>
    <rect x="17.6" y="12" width="3.2" height="3.2" rx="1"/>`,
  bluetooth: `
    <path d="m7 7.2 10 9.6-5 4.2V3l5 4.2-10 9.6"/>`,
  "chevron-down": `<path d="m6 9.5 6 6 6-6"/>`,
  "chevron-right": `<path d="m9.5 6 6 6-6 6"/>`,
  "chevron-left": `<path d="m14.5 6-6 6 6 6"/>`,
  "arrow-right": `<path d="M4.5 12h15"/><path d="m13.5 6 6 6-6 6"/>`,
  "arrow-up-right": `<path d="M7 17 17 7"/><path d="M8.5 7H17v8.5"/>`,
  check: `<path d="m5 12.5 4.5 4.5L19 7.5"/>`,
  close: `<path d="M6 6l12 12M18 6 6 18"/>`,
  plus: `<path d="M12 5v14M5 12h14"/>`,
  minus: `<path d="M5 12h14"/>`,
  search: `<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.2 4.2"/>`,
  download: `<path d="M12 3.8v11.4"/><path d="m7.6 11 4.4 4.4 4.4-4.4"/><path d="M4.5 18.5v1.2h15v-1.2"/>`,
  upload: `<path d="M12 15.2V3.8"/><path d="m7.6 8 4.4-4.4L16.4 8"/><path d="M4.5 18.5v1.2h15v-1.2"/>`,
  trash: `
    <path d="M4.5 6.8h15"/><path d="M9.2 4h5.6l.8 2.8H8.4L9.2 4Z"/>
    <path d="M6.6 6.8 7.5 20h9l.9-13.2"/>
    <path d="M10.4 10.6v5.8M13.6 10.6v5.8"/>`,
  edit: `<path d="M4 20h4.2L19 9.2a2.4 2.4 0 0 0-3.4-3.4L4.8 16.6 4 20Z"/><path d="m14.2 7.2 2.6 2.6"/>`,
  copy: `
    <rect x="8.6" y="8.6" width="10.8" height="10.8" rx="2.2"/>
    <path d="M5.8 14.8H5a1.8 1.8 0 0 1-1.8-1.8V5A1.8 1.8 0 0 1 5 3.2h8a1.8 1.8 0 0 1 1.8 1.8v.6"/>`,
  refresh: `<path d="M20 12a8 8 0 1 1-2.6-5.9"/><path d="M20.2 4.2v4.4h-4.4"/>`,
  restore: `<path d="M4 12a8 8 0 1 0 2.6-5.9"/><path d="M3.8 4.2v4.4h4.4"/>`,
  lock: `
    <rect x="5" y="10.4" width="14" height="9.6" rx="2.4"/>
    <path d="M8.4 10.4V7.8a3.6 3.6 0 0 1 7.2 0v2.6"/>
    <path d="M12 14.2v2.2"/>`,
  plug: `
    <path d="M9 3.5v4M15 3.5v4"/>
    <path d="M6.4 7.5h11.2v3.2a5.6 5.6 0 0 1-5.6 5.6 5.6 5.6 0 0 1-5.6-5.6V7.5Z"/>
    <path d="M12 16.3v4.2"/>`,
  server: `
    <rect x="3.2" y="3.8" width="17.6" height="7" rx="2"/>
    <rect x="3.2" y="13.2" width="17.6" height="7" rx="2"/>
    <path d="M6.8 7.3h.01M6.8 16.7h.01"/>
    <path d="M17.2 7.3h.01M17.2 16.7h.01"/>`,
  chip: `
    <rect x="6.4" y="6.4" width="11.2" height="11.2" rx="2.4"/>
    <path d="M9.8 9.8h4.4v4.4H9.8z"/>
    <path d="M9 3.2v3.2M15 3.2v3.2M9 17.6v3.2M15 17.6v3.2M3.2 9h3.2M3.2 15h3.2M17.6 9h3.2M17.6 15h3.2"/>`,
  sun: `
    <circle cx="12" cy="12" r="4.2"/>
    <path d="M12 2.6v2.4M12 19v2.4M2.6 12H5M19 12h2.4M5.3 5.3l1.7 1.7M17 17l1.7 1.7M18.7 5.3 17 7M7 17l-1.7 1.7"/>`,
  moon: `<path d="M20 14.4A8.4 8.4 0 0 1 9.6 4a8.4 8.4 0 1 0 10.4 10.4Z"/>`,
  monitor: `
    <rect x="2.8" y="4" width="18.4" height="12.6" rx="2.2"/>
    <path d="M9 20.2h6M12 16.6v3.6"/>`,
  zap: `<path d="M13.2 2.8 4.8 13.6h5.4l-1.4 7.6 8.4-10.8h-5.4l1.4-7.6Z"/>`,
  clock: `<circle cx="12" cy="12" r="8.4"/><path d="M12 7.2v5l3.2 1.9"/>`,
  "alert-triangle": `
    <path d="M10.4 4.3a1.9 1.9 0 0 1 3.2 0l7.1 12.4a1.9 1.9 0 0 1-1.6 2.8H4.9a1.9 1.9 0 0 1-1.6-2.8L10.4 4.3Z"/>
    <path d="M12 9.2v4.2M12 16.6h.01"/>`,
  info: `<circle cx="12" cy="12" r="8.4"/><path d="M12 11v5.2M12 7.8h.01"/>`,
  shield: `
    <path d="M12 3 5 6v5.4c0 4.4 2.9 7.6 7 9.6 4.1-2 7-5.2 7-9.6V6l-7-3Z"/>
    <path d="m9.2 12 2 2 3.6-3.8"/>`,
  palette: `
    <path d="M12 3.2a8.8 8.8 0 0 0 0 17.6c1.5 0 2.2-.9 2.2-2.1 0-1.5-1-1.7-1-2.9 0-1 .8-1.8 1.9-1.8h1.7a4 4 0 0 0 4-4A8.8 8.8 0 0 0 12 3.2Z"/>
    <path d="M7.4 8.2h.01M11.2 6.4h.01M15 7.4h.01M6.8 12.2h.01"/>`,
  "external-link": `<path d="M13.5 5H19v5.5"/><path d="M19 5 10.5 13.5"/><path d="M17 14v4.2a1.8 1.8 0 0 1-1.8 1.8H5.8A1.8 1.8 0 0 1 4 18.2V8.8A1.8 1.8 0 0 1 5.8 7H10"/>`,
  activity: `<path d="M3 12h3.4l2.4-6.4 4 12.8 2.6-6.4H21"/>`,
  play: `<path d="M8 5.6v12.8L19 12 8 5.6Z"/>`,
  terminal: `<rect x="2.8" y="4" width="18.4" height="16" rx="2.4"/><path d="m7 9.4 2.8 2.8L7 15M12.6 15.2h4.4"/>`,
  folder: `<path d="M3.2 7.4A2.2 2.2 0 0 1 5.4 5.2h3.8l2 2.4h7.4a2.2 2.2 0 0 1 2.2 2.2v7.8a2.2 2.2 0 0 1-2.2 2.2H5.4a2.2 2.2 0 0 1-2.2-2.2V7.4Z"/>`,
  link: `<path d="M10.5 13.5a3.6 3.6 0 0 0 5.1 0l3-3a3.6 3.6 0 1 0-5.1-5.1l-1.4 1.4"/><path d="M13.5 10.5a3.6 3.6 0 0 0-5.1 0l-3 3a3.6 3.6 0 1 0 5.1 5.1l1.4-1.4"/>`,
  send: `<path d="m3.4 11.4 17.2-8-8 17.2-2.2-7L3.4 11.4Z"/><path d="m10.4 13.6 4.8-4.8"/>`,
  eye: `<path d="M2.4 12S5.8 5.6 12 5.6 21.6 12 21.6 12 18.2 18.4 12 18.4 2.4 12 2.4 12Z"/><circle cx="12" cy="12" r="3.1"/>`,
  "eye-off": `<path d="m4 4 16 16"/><path d="M9.8 5.9A9.7 9.7 0 0 1 12 5.6c6.2 0 9.6 6.4 9.6 6.4a15 15 0 0 1-3.2 4"/><path d="M6.3 7.7A15.7 15.7 0 0 0 2.4 12S5.8 18.4 12 18.4c1.3 0 2.5-.3 3.6-.8"/><path d="M10.2 10.2a2.5 2.5 0 0 0 3.6 3.6"/>`,
  "more-horizontal": `<circle cx="5.4" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="18.6" cy="12" r="1.4" fill="currentColor" stroke="none"/>`,
  gamepad: `
    <path d="M7.6 8.4h8.8a4.6 4.6 0 0 1 4.5 5.5l-.6 3.2a2.3 2.3 0 0 1-4 1.2l-1.8-2h-5l-1.8 2a2.3 2.3 0 0 1-4-1.2l-.6-3.2a4.6 4.6 0 0 1 4.5-5.5Z"/>
    <path d="M8.4 11.6v2.4M7.2 12.8h2.4M15.4 12h.01M17.6 14.2h.01"/>`,
  wave: `<path d="M3 12c1.5-5 3-5 4.5 0s3 5 4.5 0 3-5 4.5 0 3 5 4.5 0"/>`,
  target: `<circle cx="12" cy="12" r="8.2"/><circle cx="12" cy="12" r="3.6"/><path d="M12 3.8v2.4M12 17.8v2.4M3.8 12h2.4M17.8 12h2.4"/>`,
  power: `<path d="M12 3.4v7.4"/><path d="M7.2 6.6a7 7 0 1 0 9.6 0"/>`,
  save: `<path d="M5.2 4h11l3.8 3.8V20H4V4h1.2Z"/><path d="M8.4 4v5.2h7.2V4"/><path d="M8.4 20v-5.6h7.2V20"/>`,
  droplet: `<path d="M12 3.4s6 6.2 6 10.2a6 6 0 0 1-12 0c0-4 6-10.2 6-10.2Z"/>`,
  monitorSmartphone: `<rect x="2.6" y="4" width="13.6" height="10" rx="1.8"/><path d="M7 17.6h5"/><path d="M9.5 14v3.6"/><rect x="17" y="8.6" width="4.4" height="10.4" rx="1.4"/>`,
  rotate: `<path d="M21 5.6v5.2h-5.2"/><path d="M20.4 10.8A8.6 8.6 0 1 0 19 16.9"/>`,
  dot: `<circle cx="12" cy="12" r="3.2" fill="currentColor" stroke="none"/>`,
};

const ALIASES = {
  dashboard: "overview",
  keys: "keyboard",
  lighting: "sparkles",
  performance: "gauge",
  settings: "sliders",
  power: "power",
  close: "close",
};

export function icon(name, { size = 18, cls = "", strokeWidth = 1.7, label = null } = {}) {
  const markup = PATHS[name] || PATHS[ALIASES[name]] || PATHS.info;
  const span = document.createElement("span");
  span.className = `icon${cls ? " " + cls : ""}`;
  span.style.width = `${size}px`;
  span.style.height = `${size}px`;
  span.setAttribute("aria-hidden", label ? "false" : "true");
  if (label) span.setAttribute("aria-label", label);
  span.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="${strokeWidth}" stroke-linecap="round" stroke-linejoin="round">${markup}</svg>`;
  return span;
}

/** Brand glyph (white keyboard on a gradient square painted by CSS). */
export function brandMark() {
  const span = document.createElement("span");
  span.className = "brand-mark";
  span.setAttribute("aria-hidden", "true");
  span.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
    <rect x="2.5" y="6.2" width="19" height="11.6" rx="2.4"/>
    <path d="M6 9.9h.01M9.2 9.9h.01M12.4 9.9h.01M15.6 9.9h.01M18.8 9.9h.01"/>
    <path d="M6 13h.01M9.2 13h.01M12.4 13h.01M15.6 13h.01M18.8 13h.01"/>
    <path d="M8.2 16.2h7.6"/>
  </svg>`;
  return span;
}

export function logoWordmark() {
  const wrap = document.createElement("span");
  wrap.className = "brand-text";
  wrap.innerHTML = `<span class="brand-name">EWEADN</span><span class="brand-sub">X87 Linux Driver</span>`;
  return wrap;
}
