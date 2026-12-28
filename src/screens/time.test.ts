import { expect, test } from "vitest";
import { dayName, shortDay } from "./time";

const day = (year: number, month: number, date: number) =>
  new Date(year, month - 1, date, 12).getTime() / 1000;

test("dates name the year only when it is not this one", () => {
  const now = day(2026, 12, 28);
  expect(dayName(day(2026, 3, 4), now)).not.toContain("2026");
  expect(dayName(day(2025, 12, 28), now)).toContain("2025");
  expect(shortDay(day(2026, 3, 4), now)).not.toMatch(/26/);
  expect(shortDay(day(2025, 3, 4), now)).toMatch(/25/);
});

test("yesterday is named across a new year", () => {
  expect(dayName(day(2026, 12, 31), day(2027, 1, 1))).toMatch(/^Yesterday, .*2026/);
});
