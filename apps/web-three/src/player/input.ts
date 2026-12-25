import { useSyncExternalStore } from "react";

/** A mouse or trackpad: something that hovers and points precisely. */
const MOUSE = "(any-hover: hover) and (any-pointer: fine)";

/** Whether the browser can give the page the mouse; phones and tablets cannot. */
const canLockPointer = typeof Element !== "undefined" && "requestPointerLock" in Element.prototype;

function subscribeMouse(changed: () => void) {
  const query = window.matchMedia(MOUSE);
  query.addEventListener("change", changed);
  return () => query.removeEventListener("change", changed);
}

/** Whether this device can walk through the world: the player has no touch controls. */
export function useCanWalk(): boolean {
  const mouse = useSyncExternalStore(subscribeMouse, () => window.matchMedia(MOUSE).matches);
  return mouse && canLockPointer;
}

function subscribePointerLock(changed: () => void) {
  document.addEventListener("pointerlockchange", changed);
  return () => document.removeEventListener("pointerlockchange", changed);
}

/** Whether the world has the mouse now. */
export function usePointerLocked(): boolean {
  return useSyncExternalStore(subscribePointerLock, () => document.pointerLockElement != null);
}
