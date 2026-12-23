// Windows has no flag emoji, so small flags are drawn here (24x16, simplified).
const rect = (x, y, w, h, fill) => `<path fill="${fill}" d="M${x} ${y}h${w}v${h}h${-w}z"/>`;

function star(cx, cy, r, fill, turn = 0) {
  const points = [];
  for (let i = 0; i < 10; i++) {
    const radius = i % 2 ? r * 0.4 : r;
    const angle = (i * Math.PI) / 5 - Math.PI / 2 + turn;
    points.push(`${(cx + radius * Math.cos(angle)).toFixed(2)},${(cy + radius * Math.sin(angle)).toFixed(2)}`);
  }
  return `<polygon fill="${fill}" points="${points.join(" ")}"/>`;
}

const unionJack = (w, h) =>
  rect(0, 0, w, h, "#012169") +
  `<path stroke="#fff" stroke-width="${h / 5}" d="M0 0L${w} ${h}M${w} 0L0 ${h}"/>` +
  `<path stroke="#c8102e" stroke-width="${h / 12}" d="M0 0L${w} ${h}M${w} 0L0 ${h}"/>` +
  `<path stroke="#fff" stroke-width="${h / 3}" d="M${w / 2} 0V${h}M0 ${h / 2}H${w}"/>` +
  `<path stroke="#c8102e" stroke-width="${h / 5}" d="M${w / 2} 0V${h}M0 ${h / 2}H${w}"/>`;

const southernCross = (fill, r) =>
  [[18, 3], [21, 6.5], [15.5, 7.5], [18, 13]].map(([x, y]) => star(x, y, r, fill)).join("");

const COUNTRIES = {
  US: ["United States", rect(0, 0, 24, 16, "#fff") + [0, 1, 2, 3, 4, 5, 6].map((i) => rect(0, i * 2.46, 24, 1.23, "#b22234")).join("") +
    rect(0, 0, 11, 8.6, "#3c3b6e") + [2, 5.5, 9].flatMap((x) => [2, 4.3, 6.6].map((y) => `<circle cx="${x}" cy="${y}" r=".7" fill="#fff"/>`)).join("")],
  EU: ["Eurozone", rect(0, 0, 24, 16, "#003399") +
    Array.from({ length: 12 }, (_, i) => star(12 + 5 * Math.sin((i * Math.PI) / 6), 8 - 5 * Math.cos((i * Math.PI) / 6), 1.1, "#ffcc00")).join("")],
  DE: ["Germany", rect(0, 0, 24, 5.4, "#000") + rect(0, 5.33, 24, 5.4, "#dd0000") + rect(0, 10.66, 24, 5.34, "#ffce00")],
  FR: ["France", rect(0, 0, 8, 16, "#0055a4") + rect(8, 0, 8, 16, "#fff") + rect(16, 0, 8, 16, "#ef4135")],
  IT: ["Italy", rect(0, 0, 8, 16, "#009246") + rect(8, 0, 8, 16, "#fff") + rect(16, 0, 8, 16, "#ce2b37")],
  ES: ["Spain", rect(0, 0, 24, 16, "#aa151b") + rect(0, 4, 24, 8, "#f1bf00")],
  GB: ["United Kingdom", unionJack(24, 16)],
  TR: ["Turkey", rect(0, 0, 24, 16, "#e30a17") + '<circle cx="9" cy="8" r="4" fill="#fff"/><circle cx="10" cy="8" r="3.2" fill="#e30a17"/>' + star(14.6, 8, 2, "#fff", -Math.PI / 2)],
  JP: ["Japan", rect(0, 0, 24, 16, "#fff") + '<circle cx="12" cy="8" r="4.8" fill="#bc002d"/>'],
  AU: ["Australia", rect(0, 0, 24, 16, "#012169") + unionJack(12, 8) + star(6, 12, 2.2, "#fff") + southernCross("#fff", 1.3)],
  NZ: ["New Zealand", rect(0, 0, 24, 16, "#012169") + unionJack(12, 8) + southernCross("#fff", 1.8) + southernCross("#c8102e", 1.2)],
  CA: ["Canada", rect(0, 0, 24, 16, "#fff") + rect(0, 0, 6, 16, "#d52b1e") + rect(18, 0, 6, 16, "#d52b1e") +
    '<path fill="#d52b1e" d="M12 2.5l1.1 2 1.2-.6-.5 3 1.5-1.4.3.9 1.6-.2-.7 1.7.8.5-2.9 2.3.3 1-2.5-.4.1 2.2h-.6l.1-2.2-2.5.4.3-1-2.9-2.3.8-.5-.7-1.7 1.6.2.3-.9 1.5 1.4-.5-3 1.2.6z"/>'],
  CH: ["Switzerland", rect(0, 0, 24, 16, "#d52b1e") + rect(10.4, 3, 3.2, 10, "#fff") + rect(7, 6.4, 10, 3.2, "#fff")],
  CN: ["China", rect(0, 0, 24, 16, "#de2910") + star(5, 5, 3, "#ffde00") + [[10, 2], [12, 4], [12, 7], [10, 9]].map(([x, y]) => star(x, y, 1.1, "#ffde00")).join("")],
};

// The backup source sends currency codes in place of country codes.
const CURRENCY_COUNTRY = { USD: "US", EUR: "EU", GBP: "GB", TRY: "TR", JPY: "JP", AUD: "AU", CAD: "CA", CHF: "CH", CNY: "CN", NZD: "NZ", UK: "GB" };
const findCountry = (code) => COUNTRIES[CURRENCY_COUNTRY[code] || code];

function countryName(code) {
  return findCountry(code)?.[0] ?? code;
}

function flagHtml(code) {
  const country = findCountry(code);
  return country ? `<svg class="flag" viewBox="0 0 24 16" aria-hidden="true">${country[1]}</svg>` : "";
}
