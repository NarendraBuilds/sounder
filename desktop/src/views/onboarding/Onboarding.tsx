/**
 * First-run wizard (PRD §12.3), shown while `settings.ui.onboardingComplete` is false:
 * virtual cable → mic & meter → game setup → preset → PTT key → optional pairing → done.
 */
import { useEffect, useRef, useState } from "react";
import { Icon } from "../../components/Icon";
import { useApp } from "../../store/app";
import { confirmDialog } from "../../store/dialogs";
import { useUi } from "../../store/ui";
import { CableStep, DeckStep, DoneStep, GameStep, MicStep, PresetStep, PttStep } from "./steps";

/** Wizard steps in order. */
export const ONBOARDING_STEPS = [
  { id: "cable", title: "Set up the virtual mic" },
  { id: "mic", title: "Pick your mic and headphones" },
  { id: "game", title: "Set up your game" },
  { id: "preset", title: "Choose a voice" },
  { id: "ptt", title: "Push-to-talk" },
  { id: "deck", title: "Pair your phone (optional)" },
  { id: "done", title: "You're ready" },
] as const;

/** Persist completion (the app then shows the main window). */
export async function completeOnboarding(): Promise<boolean> {
  const ui = useUi.getState();
  if (ui.pairing) await ui.cancelPairing();
  return useApp.getState().updateSettings((d) => void (d.ui.onboardingComplete = true));
}

/** The seven-step first-run wizard. */
export function Onboarding() {
  const [index, setIndex] = useState(0);
  const [profileId, setProfileId] = useState<string | null>(() => useApp.getState().state?.activeProfileId ?? null);
  const [finishing, setFinishing] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const step = ONBOARDING_STEPS[index]!;
  const last = index === ONBOARDING_STEPS.length - 1;

  useEffect(() => {
    void useApp.getState().loadDevices();
  }, []);
  useEffect(() => heading.current?.focus(), [index]);

  const finish = async () => {
    setFinishing(true);
    const ok = await completeOnboarding();
    if (!ok) setFinishing(false);
  };

  const skip = async () => {
    if (await confirmDialog({ title: "Skip setup?", message: "You can run it again from Settings → Interface & About.", confirmLabel: "Skip" })) await finish();
  };

  return (
    <main className="onboarding">
      <div className="onboarding-card card">
        <header className="onboarding-head">
          <div className="brand">
            <img src="/logo.svg" alt="" width={28} height={28} /> Sounder setup
          </div>
          <button type="button" className="link-btn" onClick={() => void skip()}>
            Skip setup
          </button>
        </header>
        <ol className="stepper" aria-label="Setup progress">
          {ONBOARDING_STEPS.map((s, i) => (
            <li key={s.id} className={i === index ? "current" : i < index ? "done" : ""} aria-current={i === index ? "step" : undefined}>
              <span className="sr-only">{`Step ${i + 1}: ${s.title}${i < index ? " (done)" : ""}`}</span>
              <span aria-hidden="true">{i < index ? "✓" : i + 1}</span>
            </li>
          ))}
        </ol>
        <section className="onboarding-body" aria-labelledby="onboarding-title">
          <h1 id="onboarding-title" ref={heading} tabIndex={-1}>
            {step.title}
          </h1>
          <p className="hint">
            Step {index + 1} of {ONBOARDING_STEPS.length}
          </p>
          {step.id === "cable" && <CableStep />}
          {step.id === "mic" && <MicStep />}
          {step.id === "game" && <GameStep profileId={profileId} onPick={setProfileId} />}
          {step.id === "preset" && <PresetStep />}
          {step.id === "ptt" && <PttStep profileId={profileId} />}
          {step.id === "deck" && <DeckStep />}
          {step.id === "done" && <DoneStep />}
        </section>
        <footer className="onboarding-foot">
          <button type="button" className="btn" disabled={index === 0} onClick={() => setIndex((i) => Math.max(0, i - 1))}>
            Back
          </button>
          <span className="spacer" />
          {last ? (
            <button type="button" className="btn btn-primary" disabled={finishing} onClick={() => void finish()}>
              <Icon name="check" size={16} /> {finishing ? "Saving…" : "Finish setup"}
            </button>
          ) : (
            <button type="button" className="btn btn-primary" onClick={() => setIndex((i) => i + 1)}>
              {step.id === "deck" ? "Next (or skip)" : "Next"}
            </button>
          )}
        </footer>
      </div>
    </main>
  );
}
