/** Controls for one effect parameter (`ParamDef` from lib/effects): sliders, selects, optional values, EQ bands. */
import type { EffectSpec, EqBand, FilterKind } from "../../bindings";
import { Icon } from "../../components/Icon";
import { SelectField, Slider } from "../../components/controls";
import { effectParam, FILTER_KINDS, formatParam, fromSliderPos, setEffectParam, setEqBand, toSliderPos, type BandsParam, type NumberParam, type OptionalNumberParam, type ParamDef, type SelectParam } from "../../lib/effects";

/** Slider resolution for logarithmic parameters. */
const LOG_STEPS = 1000;

/** A numeric slider; logarithmic params use a 0..1000 position scale. */
export function NumberSlider({ param, value, onChange, label }: { param: NumberParam | OptionalNumberParam; value: number; onChange(v: number): void; label?: string }) {
  const text = (v: number) => formatParam(param, v);
  if (param.log) {
    return (
      <Slider
        label={label ?? param.label}
        min={0}
        max={LOG_STEPS}
        step={1}
        value={Math.round(toSliderPos(param, value) * LOG_STEPS)}
        format={(p) => text(fromSliderPos(param, p / LOG_STEPS))}
        onChange={(p) => onChange(fromSliderPos(param, p / LOG_STEPS))}
      />
    );
  }
  return <Slider label={label ?? param.label} min={param.min} max={param.max} step={param.integer ? 1 : param.step} value={value} format={text} onChange={onChange} />;
}

function SelectControl({ param, effect, onChange }: { param: SelectParam; effect: EffectSpec; onChange(e: EffectSpec): void }) {
  const current = effectParam(effect, param.key);
  return (
    <SelectField
      label={param.label}
      value={String(current)}
      options={param.options.map((o) => ({ value: String(o.value), label: o.label }))}
      onChange={(v) => {
        const opt = param.options.find((o) => String(o.value) === v);
        if (opt) onChange(setEffectParam(effect, param.key, opt.value));
      }}
    />
  );
}

function OptionalControl({ param, effect, onChange }: { param: OptionalNumberParam; effect: EffectSpec; onChange(e: EffectSpec): void }) {
  const raw = effectParam(effect, param.key);
  const on = typeof raw === "number";
  return (
    <div className="optional-param">
      <label className="check">
        <input type="checkbox" checked={on} onChange={(e) => onChange(setEffectParam(effect, param.key, e.currentTarget.checked ? param.defaultValue : null))} />
        {param.toggleLabel}
      </label>
      {on && <NumberSlider param={param} value={raw} onChange={(v) => onChange(setEffectParam(effect, param.key, v))} />}
    </div>
  );
}

const BAND_HZ: NumberParam = { kind: "number", key: "hz", label: "Frequency", min: 20, max: 20000, step: 1, unit: " Hz", log: true };
const BAND_GAIN: NumberParam = { kind: "number", key: "gainDb", label: "Gain", min: -24, max: 24, step: 0.5, unit: " dB" };
const BAND_Q: NumberParam = { kind: "number", key: "q", label: "Q", min: 0.1, max: 18, step: 0.1, unit: "" };

/** Editor for the parametric EQ bands. */
export function EqBandsEditor({ param, effect, onChange }: { param: BandsParam; effect: EffectSpec; onChange(e: EffectSpec): void }) {
  if (effect.type !== "eq") return null;
  const bands = effect.bands;
  const set = (i: number, patch: Partial<EqBand>) => onChange(setEqBand(effect, i, { ...bands[i]!, ...patch }));
  return (
    <div className="eq-bands">
      {bands.map((b, i) => (
        <fieldset key={i} className="eq-band">
          <legend>Band {i + 1}</legend>
          <SelectField<FilterKind> label="Type" value={b.kind} options={FILTER_KINDS} onChange={(kind) => set(i, { kind })} />
          <NumberSlider param={BAND_HZ} value={b.hz} onChange={(hz) => set(i, { hz })} />
          <NumberSlider param={BAND_GAIN} value={b.gainDb} onChange={(gainDb) => set(i, { gainDb })} />
          <NumberSlider param={BAND_Q} value={b.q} onChange={(q) => set(i, { q })} />
          <button type="button" className="icon-btn" aria-label={`Remove band ${i + 1}`} onClick={() => onChange({ ...effect, bands: bands.filter((_, j) => j !== i) })}>
            <Icon name="trash" size={14} />
          </button>
        </fieldset>
      ))}
      {bands.length < param.maxBands && (
        <button type="button" className="btn btn-sm" onClick={() => onChange({ ...effect, bands: [...bands, { kind: "peak", hz: 1000, gainDb: 0, q: 1 }] })}>
          <Icon name="plus" size={14} /> Add band
        </button>
      )}
    </div>
  );
}

/** Control for any parameter definition. */
export function ParamControl({ param, effect, onChange }: { param: ParamDef; effect: EffectSpec; onChange(e: EffectSpec): void }) {
  switch (param.kind) {
    case "number": {
      const v = effectParam(effect, param.key);
      return <NumberSlider param={param} value={typeof v === "number" ? v : param.min} onChange={(x) => onChange(setEffectParam(effect, param.key, x))} />;
    }
    case "optionalNumber":
      return <OptionalControl param={param} effect={effect} onChange={onChange} />;
    case "select":
      return <SelectControl param={param} effect={effect} onChange={onChange} />;
    case "bands":
      return <EqBandsEditor param={param} effect={effect} onChange={onChange} />;
  }
}
