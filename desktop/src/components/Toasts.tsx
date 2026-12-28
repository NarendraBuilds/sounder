/** Toast stack (bottom-right), announced politely (errors assertively). */
import { useToasts } from "../store/toasts";
import { Icon, type IconName } from "./Icon";

const ICONS: Record<string, IconName> = { info: "info", success: "check", warning: "alert", error: "alert" };

/** Renders queued toasts (polite live region; errors are assertive). */
export function Toasts() {
  const toasts = useToasts((s) => s.toasts);
  const dismiss = useToasts((s) => s.dismiss);
  return (
    <div className="toasts" aria-live="polite" aria-relevant="additions">
      {toasts.map((t) => (
        <div key={t.id} className={`toast toast-${t.level}`} role={t.level === "error" ? "alert" : "status"}>
          <Icon name={ICONS[t.level] ?? "info"} />
          <span className="toast-msg">{t.message}</span>
          <button type="button" className="icon-btn" aria-label="Dismiss notification" onClick={() => dismiss(t.id)}>
            <Icon name="close" size={14} />
          </button>
        </div>
      ))}
    </div>
  );
}
