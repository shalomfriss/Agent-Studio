import { describe, it, expect } from "vitest";
import { isAppError, toAppError } from "./api";
import type { AppError } from "./types";

describe("error normalization", () => {
  it("recognizes an AppError shape", () => {
    const err: AppError = { code: "conflict", message: "revision conflict", retryable: false };
    expect(isAppError(err)).toBe(true);
    expect(isAppError("nope")).toBe(false);
    expect(isAppError(null)).toBe(false);
  });

  it("passes AppErrors through and wraps unknowns", () => {
    const err: AppError = { code: "not_found", message: "missing", retryable: false };
    expect(toAppError(err)).toBe(err);

    const wrapped = toAppError("boom");
    expect(wrapped.code).toBe("internal");
    expect(wrapped.message).toBe("boom");

    const fallback = toAppError(new Error("x"));
    expect(fallback.code).toBe("internal");
  });
});
