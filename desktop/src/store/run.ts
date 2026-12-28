/** Run a backend command, turning rejections into error toasts. */
import { toast } from "./toasts";

/** Human-readable message of a rejection (Tauri rejects with strings). */
export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  if (e && typeof e === "object" && "message" in e && typeof (e as { message: unknown }).message === "string") return (e as { message: string }).message;
  return String(e);
}

/** Options for {@link run}. */
export interface RunOptions {
  /** Toast shown on success. */
  success?: string;
  /** Prefix for the error toast ("Couldn't save: …"). */
  errorPrefix?: string;
  /** Don't toast failures (caller handles them). */
  silent?: boolean;
}

/** Await a command; on failure toast the error and resolve `undefined`. */
export async function run<T>(task: Promise<T> | (() => Promise<T>), opts: RunOptions = {}): Promise<T | undefined> {
  try {
    const value = await (typeof task === "function" ? task() : task);
    if (opts.success) toast("success", opts.success);
    return value;
  } catch (e) {
    if (!opts.silent) toast("error", opts.errorPrefix ? `${opts.errorPrefix}: ${errorText(e)}` : errorText(e));
    return undefined;
  }
}
