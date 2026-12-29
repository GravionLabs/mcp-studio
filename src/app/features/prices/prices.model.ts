import type { Cost, MessageRecord, Price } from "../../core/bindings";

/** An editable row of the price table; numbers are text while the user types. */
export interface PriceDraft {
  model: string;
  input: string;
  output: string;
  cacheRead: string;
  cacheWrite: string;
  currency: string;
  /** Not saved yet, so the model name can still be edited. */
  isNew: boolean;
}

export const emptyDraft = (): PriceDraft => ({
  model: "",
  input: "",
  output: "",
  cacheRead: "",
  cacheWrite: "",
  currency: "USD",
  isNew: true,
});

export function toDraft(price: Price): PriceDraft {
  const text = (value: number | null) => (value === null ? "" : String(value));
  return {
    model: price.model,
    input: text(price.inputPerMtok),
    output: text(price.outputPerMtok),
    cacheRead: text(price.cacheReadPerMtok),
    cacheWrite: text(price.cacheWritePerMtok),
    currency: price.currency,
    isNew: false,
  };
}

/** The fields of a draft that can be wrong, each with its problem as text. */
export type PriceErrors = Partial<
  Record<"model" | "input" | "output" | "cacheRead" | "cacheWrite", string>
>;

/** Converts a draft to a price, or returns the problem of each wrong field. */
export function draftToPrice(draft: PriceDraft): Price | { errors: PriceErrors } {
  const errors: PriceErrors = {};
  const amount = (field: keyof PriceErrors, label: string, text: string): number | null => {
    const trimmed = text.trim();
    if (trimmed === "") return null;
    const value = Number(trimmed);
    if (Number.isFinite(value) && value >= 0) return value;
    errors[field] = `${label} must be a number of zero or more`;
    return null;
  };
  const required = (field: keyof PriceErrors, label: string, text: string): number => {
    if (text.trim() === "") errors[field] = `${label} is required`;
    return amount(field, label, text) ?? 0;
  };

  if (draft.model.trim() === "") errors.model = "Model is required";
  const price: Price = {
    model: draft.model.trim(),
    inputPerMtok: required("input", "Input price", draft.input),
    outputPerMtok: required("output", "Output price", draft.output),
    cacheReadPerMtok: amount("cacheRead", "Cache read price", draft.cacheRead),
    cacheWritePerMtok: amount("cacheWrite", "Cache write price", draft.cacheWrite),
    currency: draft.currency.trim().toUpperCase() || "USD",
  };
  return Object.keys(errors).length > 0 ? { errors } : price;
}

/** Formats money; costs are estimates, so they are prefixed with `~`. */
export function formatCost(cost: Cost): string {
  // JSON cannot carry NaN or infinity, so bindings type every f64 as `number | null`.
  const value = cost.amount ?? 0;
  const digits = value === 0 ? 2 : value < 0.01 ? 6 : value < 1 ? 4 : 2;
  try {
    const text = new Intl.NumberFormat(undefined, {
      style: "currency",
      currency: cost.currency,
      minimumFractionDigits: 2,
      maximumFractionDigits: digits,
    }).format(value);
    return `~${text}`;
  } catch {
    return `~${value.toFixed(digits)} ${cost.currency}`;
  }
}

/**
 * Cost of one message at a price. Tool call arguments are written by the model (output price);
 * everything else, such as results and tool definitions, is read by it (input price). The same
 * rule is used for session totals in `mcp-studio-core` (`metering.rs`).
 */
export function messageCost(
  message: Pick<MessageRecord, "method" | "tokens">,
  price: Price | undefined,
): Cost | null {
  if (!price || message.tokens === null) return null;
  const rate = (message.method === "tools/call" ? price.outputPerMtok : price.inputPerMtok) ?? 0;
  return { amount: (message.tokens * rate) / 1_000_000, currency: price.currency };
}

/** Cost of a whole tool call: its request (arguments) and its response (result). */
export function callCost(
  messages: readonly Pick<MessageRecord, "sessionId" | "jsonrpcId" | "method" | "tokens">[],
  call: Pick<MessageRecord, "sessionId" | "jsonrpcId">,
  price: Price | undefined,
): Cost | null {
  if (!price || call.jsonrpcId === null) return null;
  const parts = messages.filter(
    (m) => m.sessionId === call.sessionId && m.jsonrpcId === call.jsonrpcId,
  );
  const costs = parts.map((m) => messageCost(m, price)).filter((c): c is Cost => c !== null);
  if (costs.length === 0) return null;
  return {
    amount: costs.reduce((sum, c) => sum + (c.amount ?? 0), 0),
    currency: price.currency,
  };
}
