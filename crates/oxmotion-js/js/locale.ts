// QuickJS has no Intl, and its own toLocaleString() ignores what it is given: a counter would
// show 1234567 instead of 1,234,567, and a date would never be in German, without an error.
// These format like "en-US", and say so if something else is asked for.

export {};

type Options = {
  minimumFractionDigits?: number;
  maximumFractionDigits?: number;
  useGrouping?: boolean | "auto" | "always" | "min2";
};
const OPTIONS = ["minimumFractionDigits", "maximumFractionDigits", "useGrouping"];
/** From how many digits on a number gets separators. "min2" wants two digits before the first one. */
const GROUPING = new Map<unknown, number>([
  [undefined, 4],
  [true, 4],
  ["auto", 4],
  ["always", 4],
  ["min2", 5],
  [false, Infinity],
]);

function format(value: number | bigint, options: Options): string {
  const least = digits("minimumFractionDigits", options.minimumFractionDigits) ?? 0;
  const most = digits("maximumFractionDigits", options.maximumFractionDigits) ?? Math.max(least, 3);
  if (least > most) {
    throw new RangeError("toLocaleString(): minimumFractionDigits must not be larger than maximumFractionDigits");
  }
  const grouped = GROUPING.get(options.useGrouping);
  if (grouped === undefined) {
    throw new RangeError(
      `toLocaleString(): useGrouping must be true, false, "auto", "always" or "min2", got ${JSON.stringify(options.useGrouping)}`,
    );
  }
  if (Number.isNaN(value)) return "NaN";
  const sign = value < 0 || Object.is(value, -0) ? "-" : "";
  const size = value < 0 ? -value : value;
  if (size === Infinity) return `${sign}∞`;
  const text = rounded(size, most).toString().padStart(most + 1, "0");
  let whole = text.slice(0, text.length - most);
  let fraction = text.slice(text.length - most);
  while (fraction.length > least && fraction.endsWith("0")) fraction = fraction.slice(0, -1);
  if (whole.length >= grouped) whole = whole.replace(/\B(?=(\d{3})+$)/g, ",");
  return sign + whole + (fraction === "" ? "" : `.${fraction}`);
}

/**
 * `size` in steps of the last digit: 1.005 with 2 digits is 101. It rounds the digits that
 * String() shows, as browsers do. toFixed() rounds the exact value, which is a bit less than
 * 1.005, so it would be 100.
 */
function rounded(size: number | bigint, digits: number): bigint {
  if (typeof size === "bigint") return size * 10n ** BigInt(digits);
  const [mantissa, exponent] = size.toExponential().split("e");
  const shown = mantissa.replace(".", "");
  const shift = Number(exponent) - (shown.length - 1) + digits;
  if (shift >= 0) return BigInt(shown) * 10n ** BigInt(shift);
  const step = 10n ** BigInt(-shift);
  return (2n * BigInt(shown) + step) / (2n * step);
}

function digits(name: string, value: number | undefined): number | undefined {
  if (value === undefined || (Number.isInteger(value) && value >= 0 && value <= 100)) return value;
  throw new RangeError(`toLocaleString(): ${name} must be a whole number from 0 to 100, got ${String(value)}`);
}

const isEnglish = (locale: unknown) => locale === undefined || locale === "en-US" || locale === "en";

function toLocaleString(this: number | bigint, locale?: unknown, options?: object): string {
  if (!isEnglish(locale)) {
    throw new RangeError(
      `toLocaleString(): oxmotion only formats numbers like "en-US", such as 1,234.5 (got ${JSON.stringify(locale)}); to change the separators, use replaceAll()`,
    );
  }
  for (const name of Object.keys(options ?? {})) {
    if (OPTIONS.includes(name)) continue;
    throw new RangeError(`toLocaleString(): oxmotion doesn't support the option ${name}, only ${OPTIONS.join(", ")}`);
  }
  // `this` can also be an object: `new Number(3)`.
  return format(this.valueOf(), (options ?? {}) as Options);
}
for (const prototype of [Number.prototype, BigInt.prototype]) {
  Object.defineProperty(prototype, "toLocaleString", { value: toLocaleString, writable: true, configurable: true });
}

const twoDigits = (value: number) => String(value).padStart(2, "0");
const day = (date: Date) => `${date.getMonth() + 1}/${date.getDate()}/${date.getFullYear()}`;
const time = (date: Date) => {
  const hours = date.getHours();
  const minutes = `${twoDigits(date.getMinutes())}:${twoDigits(date.getSeconds())}`;
  return `${hours % 12 || 12}:${minutes} ${hours < 12 ? "AM" : "PM"}`;
};
const DATE_FORMATS = {
  toLocaleString: (date: Date) => `${day(date)}, ${time(date)}`,
  toLocaleDateString: day,
  toLocaleTimeString: time,
};
for (const [name, format] of Object.entries(DATE_FORMATS)) {
  const value = function (this: Date, locale?: unknown, options?: object): string {
    if (!isEnglish(locale) || Object.keys(options ?? {}).length > 0) {
      throw new RangeError(
        `${name}(): oxmotion only formats dates like "en-US" without options, such as ${format(new Date(2026, 11, 24, 18, 30))}; for others, use getDate(), getMonth() and getFullYear(), or a package such as date-fns`,
      );
    }
    return Number.isNaN(this.getTime()) ? "Invalid Date" : format(this);
  };
  Object.defineProperty(Date.prototype, name, { value, writable: true, configurable: true });
}
