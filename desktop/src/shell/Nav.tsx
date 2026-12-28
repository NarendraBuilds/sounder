/** Left navigation rail (Library / Voice / Hotkeys / Deck / Explore / Settings). */
import { Icon, type IconName } from "../components/Icon";
import { useApp } from "../store/app";
import { useUi, type View } from "../store/ui";

/** Navigation entries in display order. */
export const NAV_ITEMS: { view: View; label: string; icon: IconName }[] = [
  { view: "library", label: "Library", icon: "library" },
  { view: "voice", label: "Voice", icon: "voice" },
  { view: "hotkeys", label: "Hotkeys", icon: "hotkeys" },
  { view: "deck", label: "Deck", icon: "deck" },
  { view: "explore", label: "Explore", icon: "explore" },
  { view: "settings", label: "Settings", icon: "settings" },
];

/** Left navigation rail (views reachable with Ctrl+1…6). */
export function Nav() {
  const view = useUi((s) => s.view);
  const setView = useUi((s) => s.setView);
  const connected = useApp((s) => s.state?.deck.pairedDevices.filter((d) => d.connected).length ?? 0);
  const engineOk = useApp((s) => (s.state ? s.state.engine.running && s.state.engine.virtualOutputOk : true));
  return (
    <nav className="nav" aria-label="Main">
      <div className="nav-brand" aria-hidden="true">
        <img src="/logo.svg" alt="" width={28} height={28} />
        <span>Sounder</span>
      </div>
      <ul>
        {NAV_ITEMS.map((item, i) => (
          <li key={item.view}>
            <button
              type="button"
              className={`nav-item${view === item.view ? " active" : ""}`}
              aria-current={view === item.view ? "page" : undefined}
              title={`${item.label} (Ctrl+${i + 1})`}
              onClick={() => setView(item.view)}
            >
              <Icon name={item.icon} size={20} />
              <span className="nav-label">{item.label}</span>
              {item.view === "deck" && connected > 0 && (
                <span className="nav-dot good" aria-label={`${connected} deck connected`} />
              )}
              {item.view === "settings" && !engineOk && <span className="nav-dot bad" aria-label="Audio needs attention" />}
            </button>
          </li>
        ))}
      </ul>
    </nav>
  );
}
