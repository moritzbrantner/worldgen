const KEYS: readonly (readonly [keys: string, does: string])[] = [
  ["W A S D", "run, and climb a cliff"],
  ["Mouse", "look around"],
  ["Shift", "run faster"],
  ["C", "stroll"],
  ["Space", "jump, or let go of a cliff"],
  ["V", "own eyes or from behind"],
  ["B", "collision shapes"],
  ["M", "map"],
  ["Esc", "free the mouse"],
];

/** What each key does in the world. */
export function Keys({ className = "" }: { className?: string }) {
  return (
    <ul className={`flex flex-wrap gap-x-4 gap-y-2 text-xs text-slate-200 ${className}`}>
      {KEYS.map(([keys, does]) => (
        <li key={keys} className="flex items-center gap-1.5">
          <kbd className="rounded border border-white/25 bg-white/10 px-1.5 py-0.5 font-sans font-medium text-white">
            {keys}
          </kbd>
          {does}
        </li>
      ))}
    </ul>
  );
}
