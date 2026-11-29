import type { ReactNode } from "react";
import type { LucideIcon } from "lucide-react";

/* Reusable controls */
export const CONTROL_CLS =
  "w-full rounded-md border border-surface-border bg-surface-muted text-[12px] text-ink outline-none transition placeholder:text-ink-faint focus:border-brand-400 focus:bg-surface focus:ring-2 focus:ring-brand-500/10";
export const INPUT_CLS = `${CONTROL_CLS} h-8 px-2.5`;

export function Field({ label, hint, htmlFor, children }: {
  label: string; hint?: string; htmlFor?: string; children: ReactNode;
}) {
  return (
    <div className="grid grid-cols-[142px_minmax(0,1fr)] items-start gap-4 py-2.5 max-[620px]:grid-cols-1 max-[620px]:gap-1.5">
      <div className="pt-1.5">
        <label htmlFor={htmlFor} className="block text-[12px] font-medium text-ink">{label}</label>
        {hint ? <p className="mt-0.5 text-[10.5px] leading-4 text-ink-faint">{hint}</p> : null}
      </div>
      <div className="min-w-0">{children}</div>
    </div>
  );
}

export function Section({ title, desc, children }: { title: string; desc?: string; children: ReactNode }) {
  return (
    <section className="rounded-lg border border-surface-border bg-surface p-4">
      <h3 className="text-[12px] font-semibold text-ink">{title}</h3>
      {desc ? <p className="mt-1 text-[11px] leading-5 text-ink-faint">{desc}</p> : null}
      <div className="mt-2 divide-y divide-surface-border/60">{children}</div>
    </section>
  );
}

export function Toggle({ checked, onChange, label }: {
  checked: boolean; onChange: (value: boolean) => void; label: string;
}) {
  return (
    <button type="button" role="switch" aria-checked={checked} aria-label={label}
      onClick={() => onChange(!checked)}
      className={`relative h-[18px] w-8 shrink-0 rounded-full transition-colors ${
        checked ? "bg-brand-600" : "border border-surface-border bg-surface-sunken"}`}>
      <span className={`absolute top-[2px] h-[14px] w-[14px] rounded-full bg-white shadow-sm transition-all ${
        checked ? "left-[16px]" : "left-[2px]"}`} />
    </button>
  );
}

export function TextInput({ id, value, onChange, placeholder, type = "text", mono = false }: {
  id?: string; value: string; onChange: (value: string) => void; placeholder?: string;
  type?: "text" | "password" | "url"; mono?: boolean;
}) {
  return (
    <input id={id} type={type} value={value} placeholder={placeholder}
      onChange={(event) => onChange(event.target.value)}
      className={`${INPUT_CLS} ${mono ? "font-mono text-[11.5px]" : ""}`} />
  );
}

export function NumberInput({ id, value, onChange, min = 0, max = 3600, suffix }: {
  id?: string; value: number; onChange: (value: number) => void;
  min?: number; max?: number; suffix?: string;
}) {
  return (
    <div className="relative">
      <input id={id} type="number" value={value} min={min} max={max}
        onChange={(event) => {
          const next = Number(event.target.value);
          onChange(Number.isFinite(next) ? Math.min(max, Math.max(min, next)) : min);
        }}
        className={`${INPUT_CLS} pr-12`} />
      {suffix ? (
        <span className="pointer-events-none absolute right-2.5 top-1/2 -translate-y-1/2 text-[10.5px] text-ink-faint">
          {suffix}
        </span>
      ) : null}
    </div>
  );
}

export function SelectInput<T extends string>({ id, value, onChange, options }: {
  id?: string; value: T; onChange: (value: T) => void;
  options: { value: T; label: string }[];
}) {
  return (
    <select id={id} value={value} onChange={(event) => onChange(event.target.value as T)}
      className={`${INPUT_CLS} appearance-none pr-7`}>
      {options.map((option) => (
        <option key={option.value} value={option.value}>{option.label}</option>
      ))}
    </select>
  );
}

export function SegmentInput<T extends string>({ value, onChange, options }: {
  value: T; onChange: (value: T) => void; options: { value: T; label: string }[];
}) {
  return (
    <div className="wb-segment !flex-wrap">
      {options.map((option) => (
        <button key={option.value} type="button"
          className={value === option.value ? "active" : ""}
          onClick={() => onChange(option.value)}>{option.label}</button>
      ))}
    </div>
  );
}

export function TextArea({ id, value, onChange, placeholder }: {
  id?: string; value: string; onChange: (value: string) => void; placeholder?: string;
}) {
  return (
    <textarea id={id} rows={5} value={value} placeholder={placeholder}
      onChange={(event) => onChange(event.target.value)}
      className={`${CONTROL_CLS} resize-y px-2.5 py-2 font-mono text-[11.5px] leading-5`} />
  );
}

export function InfoRow({ icon: Icon, title, children }: {
  icon: LucideIcon; title: string; children: ReactNode;
}) {
  return (
    <div className="flex items-start gap-2.5 py-2">
      <Icon size={14} className="mt-0.5 shrink-0 text-brand-600" />
      <div className="min-w-0">
        <div className="text-[11.5px] font-medium text-ink">{title}</div>
        <div className="mt-0.5 break-words text-[10.5px] leading-4 text-ink-faint">{children}</div>
      </div>
    </div>
  );
}

export function Badge({ tone, children }: { tone: "ok" | "muted" | "warn" | "info"; children: ReactNode }) {
  return <span className={`wb-tone wb-tone-${tone}`}>{children}</span>;
}

export function ListRow({ title, subtitle, right }: {
  title: string; subtitle?: string; right?: ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 py-2">
      <div className="min-w-0">
        <div className="truncate text-[11.5px] font-medium text-ink">{title}</div>
        {subtitle ? <div className="mt-0.5 truncate font-mono text-[10px] text-ink-faint">{subtitle}</div> : null}
      </div>
      {right ? <div className="flex shrink-0 items-center gap-1.5">{right}</div> : null}
    </div>
  );
}

export function MiniButton({ children, onClick, tone = "ghost", icon: Icon, disabled = false }: {
  children: ReactNode; onClick: () => void;
  tone?: "ghost" | "primary" | "danger"; icon?: LucideIcon; disabled?: boolean;
}) {
  const cls = tone === "primary" ? "wb-btn wb-btn-primary"
    : tone === "danger" ? "wb-btn wb-btn-danger" : "wb-btn wb-btn-ghost";
  return (
    <button type="button" className={cls} onClick={onClick} disabled={disabled}>
      {Icon ? <Icon size={13} /> : null}{children}
    </button>
  );
}
