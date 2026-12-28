/** Form controls: switch, labeled slider, select, text field and settings rows. */
import { useEffect, useId, useState, type ReactNode } from "react";

/** Props for {@link Toggle}. */
export interface ToggleProps {
  label: ReactNode;
  checked: boolean;
  onChange(checked: boolean): void;
  disabled?: boolean;
  hint?: ReactNode;
  /** Visually hide the label (still announced). */
  hideLabel?: boolean;
}

/** Accessible on/off switch. */
export function Toggle({ label, checked, onChange, disabled, hint, hideLabel }: ToggleProps) {
  const id = useId();
  return (
    <div className="toggle-row">
      <button
        id={id}
        type="button"
        role="switch"
        aria-checked={checked}
        aria-describedby={hint ? `${id}-hint` : undefined}
        className={`switch${checked ? " on" : ""}`}
        disabled={disabled}
        onClick={() => onChange(!checked)}
      >
        <span className="switch-knob" />
        <span className={hideLabel ? "sr-only" : "switch-label"}>{label}</span>
      </button>
      {hint && (
        <p id={`${id}-hint`} className="hint">
          {hint}
        </p>
      )}
    </div>
  );
}

/** Props for {@link Slider}. */
export interface SliderProps {
  label: ReactNode;
  value: number;
  min: number;
  max: number;
  step?: number;
  onChange(value: number): void;
  format?: (value: number) => string;
  disabled?: boolean;
  hint?: ReactNode;
  className?: string;
}

/** Range slider with a live value readout. Shows edits immediately even if the owner debounces saves. */
export function Slider({ label, value, min, max, step = 1, onChange, format, disabled, hint, className }: SliderProps) {
  const id = useId();
  const [local, setLocal] = useState(value);
  useEffect(() => setLocal(value), [value]);
  const text = format ? format(local) : String(local);
  return (
    <div className={`slider${className ? ` ${className}` : ""}`}>
      <div className="slider-head">
        <label htmlFor={id}>{label}</label>
        <output htmlFor={id}>{text}</output>
      </div>
      <input
        id={id}
        type="range"
        min={min}
        max={max}
        step={step}
        value={local}
        disabled={disabled}
        aria-valuetext={text}
        onChange={(e) => {
          const v = Number(e.currentTarget.value);
          setLocal(v);
          onChange(v);
        }}
      />
      {hint && <p className="hint">{hint}</p>}
    </div>
  );
}

/** Props for {@link SelectField}. */
export interface SelectFieldProps<T extends string> {
  label: ReactNode;
  value: T;
  options: readonly { value: T; label: string; disabled?: boolean }[];
  onChange(value: T): void;
  disabled?: boolean;
  hint?: ReactNode;
}

/** Labeled native select. */
export function SelectField<T extends string>({ label, value, options, onChange, disabled, hint }: SelectFieldProps<T>) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <select id={id} value={value} disabled={disabled} onChange={(e) => onChange(e.currentTarget.value as T)}>
        {options.map((o) => (
          <option key={o.value} value={o.value} disabled={o.disabled}>
            {o.label}
          </option>
        ))}
      </select>
      {hint && <p className="hint">{hint}</p>}
    </div>
  );
}

/** Props for {@link TextField}. */
export interface TextFieldProps {
  label: ReactNode;
  value: string;
  onChange(value: string): void;
  placeholder?: string;
  type?: "text" | "password" | "number" | "url";
  disabled?: boolean;
  hint?: ReactNode;
  /** Commit on blur/Enter instead of every keystroke. */
  onCommit?(value: string): void;
  maxLength?: number;
  min?: number;
  max?: number;
  autoFocus?: boolean;
}

/** Labeled input. */
export function TextField({ label, value, onChange, placeholder, type = "text", disabled, hint, onCommit, maxLength, min, max, autoFocus }: TextFieldProps) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        type={type}
        value={value}
        placeholder={placeholder}
        disabled={disabled}
        maxLength={maxLength}
        min={min}
        max={max}
        autoFocus={autoFocus}
        data-autofocus={autoFocus ? "" : undefined}
        onChange={(e) => onChange(e.currentTarget.value)}
        onBlur={(e) => onCommit?.(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") onCommit?.(e.currentTarget.value);
        }}
      />
      {hint && <p className="hint">{hint}</p>}
    </div>
  );
}

/** Props for {@link CommitField}. */
export interface CommitFieldProps extends Omit<TextFieldProps, "onChange" | "onCommit" | "value"> {
  /** Saved value; the field resets to it whenever it changes. */
  value: string;
  /**
   * Called on blur/Enter when the text differs from `value`. Returning (or resolving) `false`
   * rejects the edit and restores `value`.
   */
  onCommit(value: string): boolean | void | Promise<boolean | void>;
}

/** Text field with local edits that are only saved on blur/Enter (settings that are expensive to apply). */
export function CommitField({ value, onCommit, ...rest }: CommitFieldProps) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  return (
    <TextField
      {...rest}
      value={text}
      onChange={setText}
      onCommit={(v) => {
        if (v === value) return;
        void Promise.resolve(onCommit(v)).then((ok) => {
          if (ok === false) setText(value);
        });
      }}
    />
  );
}

/** A titled group of settings. */
export function Section({ title, children, actions, description }: { title: ReactNode; children: ReactNode; actions?: ReactNode; description?: ReactNode }) {
  return (
    <section className="card section">
      <header className="section-head">
        <h3>{title}</h3>
        {actions && <div className="section-actions">{actions}</div>}
      </header>
      {description && <p className="hint">{description}</p>}
      <div className="section-body">{children}</div>
    </section>
  );
}

/** Small pill showing a status. */
export function Badge({ tone = "neutral", children, title }: { tone?: "neutral" | "good" | "warn" | "bad" | "accent"; children: ReactNode; title?: string }) {
  return (
    <span className={`badge badge-${tone}`} title={title}>
      {children}
    </span>
  );
}
