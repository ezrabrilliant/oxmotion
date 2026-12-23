// QuickJS has no Intl, and its own toLocaleString() ignores what it is given: a counter would
// show 1234567 instead of 1,234,567, without an error. This one formats numbers like "en-US",
// and says so if something else is asked for.

export {};

type Options = { minimumFractionDigits?: number; maximumFractionDigits?: number; useGrouping?: boolean };
const OPTIONS = ["minimumFractionDigits", "maximumFractionDigits", "useGrouping"];

function format(value: number, options: Options): string {
  const least = digits("minimumFractionDigits", options.minimumFractionDigits) ?? 0;
  const most = digits("maximumFractionDigits", options.maximumFractionDigits) ?? Math.max(least, 3);
  if (least > most) {
    throw new RangeError("toLocaleString(): minimumFractionDigits must not be larger than maximumFractionDigits");
  }
  if (Number.isNaN(value)) return "NaN";
  const sign = value < 0 || Object.is(value, -0) ? "-" : "";
  const size = Math.abs(value);
  if (size === Infinity) return `${sign}∞`;
  const text = rounded(size, most).toString().padStart(most + 1, "0");
  let whole = text.slice(0, text.length - most);
  let fraction = text.slice(text.length - most);
  while (fraction.length > least && fraction.endsWith("0")) fraction = fraction.slice(0, -1);
  if (options.useGrouping !== false) whole = whole.replace(/\B(?=(\d{3})+$)/g, ",");
  return sign + whole + (fraction === "" ? "" : `.${fraction}`);
}

/**
 * `size` in steps of the last digit: 1.005 with 2 digits is 101. It rounds the digits that
 * String() shows, as browsers do. toFixed() rounds the exact value, which is a bit less than
 * 1.005, so it would be 100.
 */
function rounded(size: number, digits: number): bigint {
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

Object.defineProperty(Number.prototype, "toLocaleString", {
  value: function toLocaleString(this: number, locale?: unknown, options?: object): string {
    if (locale !== undefined && locale !== "en-US" && locale !== "en") {
      throw new RangeError(
        `toLocaleString(): oxmotion only formats numbers like "en-US", such as 1,234.5 (got ${JSON.stringify(locale)}); to change the separators, use replaceAll()`,
      );
    }
    for (const name of Object.keys(options ?? {})) {
      if (OPTIONS.includes(name)) continue;
      throw new RangeError(`toLocaleString(): oxmotion doesn't support the option ${name}, only ${OPTIONS.join(", ")}`);
    }
    return format(Number(this), (options ?? {}) as Options);
  },
  writable: true,
  configurable: true,
});
