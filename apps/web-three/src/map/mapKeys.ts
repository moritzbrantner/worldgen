/** What a key press does to the `M` map (#195). */
export type MapKeyAction = "toggle" | "close" | null;

type KeyTarget = {
  tagName?: string;
  isContentEditable?: boolean;
  closest?: (selector: string) => unknown;
} | null;

/** Dialogs whose keys operate their own controls, not the world (as the player's keys). */
const DIALOGS = "[data-settings-menu], [data-seed-workbench]";

/** Whether keys pressed on `target` type text or operate a dialog: then `M` does nothing. */
export function isTextTarget(target: unknown): boolean {
  if (!target || typeof target !== "object") return false;
  const element = target as KeyTarget;
  const tag = element?.tagName?.toUpperCase();
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  if (element?.isContentEditable) return true;
  return typeof element?.closest === "function" && element.closest(DIALOGS) != null;
}

/**
 * The map's answer to a key press: `M` toggles it unless a text field or dialog has the focus,
 * `Esc` closes it when open. Holding `M` down does not toggle it again. The pointer lock does not
 * matter: `M` reaches the page while it is locked.
 */
export function mapKeyAction(
  event: {
    code: string;
    repeat?: boolean;
    target?: unknown;
    ctrlKey?: boolean;
    metaKey?: boolean;
    altKey?: boolean;
  },
  open: boolean,
): MapKeyAction {
  if (event.code === "Escape") return open ? "close" : null;
  if (event.code !== "KeyM") return null;
  if (event.repeat || event.ctrlKey || event.metaKey || event.altKey) return null;
  if (isTextTarget(event.target)) return null;
  return "toggle";
}
