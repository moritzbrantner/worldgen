/**
 * What the main menu decides about the player, whose world keeps running behind it. Not React
 * state: the player's key handlers and frames read it.
 */
export const playerControl = {
  /** Whether the keyboard moves the player: not while the menu is open. */
  enabled: true,
  /** Whether the camera turns by itself, to show the world behind the first menu. */
  turning: false,
};

/** How fast it turns (radians a second): once around in three minutes. */
export const MENU_TURN = (2 * Math.PI) / 180;
