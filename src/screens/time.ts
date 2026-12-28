import { useEffect, useState } from "react";

const units: [string, number][] = [
  ["year", 365 * 86400],
  ["month", 30 * 86400],
  ["day", 86400],
  ["hour", 3600],
  ["minute", 60],
  ["second", 1],
];

/** "3 hours ago". */
export function ago(seconds: number): string {
  for (const [unit, length] of units) {
    const count = Math.floor(seconds / length);
    if (count >= 1) return `${count} ${unit}${count > 1 ? "s" : ""} ago`;
  }
  return "just now";
}

/** The time in Unix seconds, renewed every `every` seconds. */
export function useNow(every: number): number {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now() / 1000), every * 1000);
    return () => clearInterval(timer);
  }, [every]);
  return now;
}

/** "2:18", or "14:18" where that is the custom. AM and PM do not fit the graph. */
export function clock(at: number): string {
  return new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" })
    .formatToParts(at * 1000)
    .filter((part) => part.type !== "dayPeriod")
    .map((part) => part.value)
    .join("")
    .trim();
}

const sameYear = (a: number, b: number) =>
  new Date(a * 1000).getFullYear() === new Date(b * 1000).getFullYear();

const midnight = (at: number) => new Date(at * 1000).setHours(0, 0, 0, 0);

export const sameDay = (a: number, b: number) => midnight(a) === midnight(b);

/** "Yesterday, Sunday 27 December", with the year when it is not this one. */
export function dayName(at: number, now: number): string {
  const day = new Intl.DateTimeFormat(undefined, {
    weekday: "long",
    day: "numeric",
    month: "long",
    year: sameYear(at, now) ? undefined : "numeric",
  }).format(at * 1000);
  // Rounded, as the day the clocks change is not 24 hours long.
  const days = Math.round((midnight(now) - midnight(at)) / 86_400_000);
  return days === 1 ? `Yesterday, ${day}` : day;
}

/** "27 Dec", or "12/2025" in another year, as the graph has no room for more. */
export const shortDay = (at: number, now: number) =>
  new Intl.DateTimeFormat(
    undefined,
    sameYear(at, now)
      ? { day: "numeric", month: "short" }
      : { month: "numeric", year: "numeric" },
  ).format(at * 1000);
