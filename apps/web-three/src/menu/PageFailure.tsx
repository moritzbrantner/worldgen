import { Component, useEffect, useRef, type ReactNode } from "react";

const secondary =
  "h-11 rounded-lg border border-white/20 bg-white/10 px-4 text-sm font-medium transition hover:bg-white/20 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none";

type PageFailureProps = {
  /** Marks the alert as `data-<kind>-failure`, for the smoke scripts. */
  kind: "render" | "kit" | "generation" | "page";
  title: string;
  text: string;
  /** What the visitor can try, besides the reload. */
  steps?: readonly string[];
  /** The errors themselves, folded away. */
  details: readonly string[];
  action?: { label: string; run: () => void };
};

/** Covers the page when the world cannot be shown: what happened, what to do, and the errors. */
export function PageFailure({ kind, title, text, steps, details, action }: PageFailureProps) {
  const reload = useRef<HTMLButtonElement>(null);
  useEffect(() => reload.current?.focus(), []);
  return (
    <div className="absolute inset-0 z-30 overflow-y-auto bg-slate-950/90 text-white">
      <div className="grid min-h-full place-items-center p-6">
        <div
          role="alert"
          {...{ [`data-${kind}-failure`]: "" }}
          className="w-full max-w-lg rounded-2xl border border-red-400/30 bg-red-950/40 p-5"
        >
          <h1 className="text-lg font-semibold text-red-100">{title}</h1>
          <p className="mt-2 text-sm text-red-100/90">{text}</p>
          {steps && steps.length > 0 && (
            <ul className="mt-3 list-disc space-y-1 pl-5 text-sm text-red-100/90">
              {steps.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ul>
          )}
          <div className="mt-4 flex flex-wrap gap-2">
            <button
              ref={reload}
              type="button"
              onClick={() => window.location.reload()}
              className="h-11 rounded-lg bg-white px-4 text-sm font-semibold text-slate-950 transition hover:bg-slate-200 focus-visible:ring-4 focus-visible:ring-sky-300 focus-visible:outline-none"
            >
              Reload the page
            </button>
            {action && (
              <button type="button" onClick={action.run} className={secondary}>
                {action.label}
              </button>
            )}
          </div>
          <details className="mt-4 text-xs text-red-100/80">
            <summary className="cursor-pointer py-1">Technical details</summary>
            <ul className="mt-1 max-h-60 space-y-1 overflow-y-auto font-mono break-words">
              {details.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          </details>
        </div>
      </div>
    </div>
  );
}

/** Shows an error thrown while drawing the page instead of the blank page React leaves. */
export class PageErrorBoundary extends Component<{ children: ReactNode }, { error?: string }> {
  state: { error?: string } = {};

  static getDerivedStateFromError(error: unknown) {
    return { error: error instanceof Error ? error.message : String(error) };
  }

  render() {
    if (this.state.error === undefined) return this.props.children;
    return (
      <PageFailure
        kind="page"
        title="The page stopped working"
        text="Something went wrong while the world was starting or running. Reload to start again."
        details={[this.state.error]}
      />
    );
  }
}
