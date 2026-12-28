/** Promise-based confirm / text-prompt dialogs rendered by `<DialogHost />`. */
import { create } from "zustand";

/** A pending dialog request. */
export interface DialogRequest {
  title: string;
  message?: string;
  confirmLabel: string;
  danger: boolean;
  /** Present for text prompts. */
  input?: { label: string; value: string; placeholder?: string };
  resolve(value: string | boolean | null): void;
}

interface DialogStore {
  request: DialogRequest | null;
  open(req: DialogRequest): void;
  /** Close the current dialog with a result. */
  settle(value: string | boolean | null): void;
}

/** Pending confirm/prompt dialog, resolved by `DialogHost`. */
export const useDialogs = create<DialogStore>()((set, get) => ({
  request: null,
  open(req) {
    get().request?.resolve(null);
    set({ request: req });
  },
  settle(value) {
    const req = get().request;
    set({ request: null });
    req?.resolve(value);
  },
}));

/** Ask for confirmation. Resolves `true` when confirmed. */
export function confirmDialog(opts: { title: string; message?: string; confirmLabel?: string; danger?: boolean }): Promise<boolean> {
  return new Promise((resolve) => {
    useDialogs.getState().open({
      title: opts.title,
      message: opts.message,
      confirmLabel: opts.confirmLabel ?? "OK",
      danger: opts.danger ?? false,
      resolve: (v) => resolve(v === true),
    });
  });
}

/** Ask for a line of text. Resolves the trimmed text, or `null` if cancelled/empty. */
export function promptDialog(opts: { title: string; label: string; value?: string; placeholder?: string; message?: string; confirmLabel?: string }): Promise<string | null> {
  return new Promise((resolve) => {
    useDialogs.getState().open({
      title: opts.title,
      message: opts.message,
      confirmLabel: opts.confirmLabel ?? "Save",
      danger: false,
      input: { label: opts.label, value: opts.value ?? "", placeholder: opts.placeholder },
      resolve: (v) => resolve(typeof v === "string" && v.trim() ? v.trim() : null),
    });
  });
}
