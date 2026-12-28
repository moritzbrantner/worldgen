import { useEffect, useRef } from "react";
import { useFrame, useThree } from "@react-three/fiber";
import { useRapier, type RapierCollider } from "@react-three/rapier";
import { Matrix4, Quaternion, Vector3, type Camera } from "three";
import { CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS, playerStatus } from "./body";
import { shapeEdges } from "./collisionEdges";
import { solidOf, type Contact } from "./movement";
import { playerView } from "./view";

/**
 * The collision shapes round the player over the picture (`B`, `?collision=1`), to hold them
 * against what is drawn: every collider Rapier has near it as lines, the player's capsule, where it
 * touches something, and the places it got stuck. A diagnostic on a canvas of its own, the same
 * over both lanes; nothing in the world's scene draws collision (#194).
 */

/** How far round the player the shapes are drawn (m). */
const REACH = 12;
const COLOURS: Record<Contact["solid"], string> = {
  ground: "#7dd3fc",
  building: "#fbbf24",
  tree: "#4ade80",
  rock: "#f472b6",
  unknown: "#ffffff",
};
const CONTACT = "#ef4444";

/** Points round the capsule's outline. */
function capsuleEdges(): Float32Array {
  const edges: number[] = [];
  const steps = 16;
  const ring = (at: (angle: number) => [number, number, number], from: number, to: number) => {
    for (let i = 0; i < steps; i += 1) {
      const angle = (step: number) => from + ((to - from) * step) / steps;
      edges.push(...at(angle(i)), ...at(angle(i + 1)));
    }
  };
  const [half, r] = [CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS];
  for (const y of [half, -half]) {
    ring((a) => [Math.cos(a) * r, y, Math.sin(a) * r], 0, 2 * Math.PI);
    const up = Math.sign(y);
    ring((a) => [Math.cos(a) * r, y + up * Math.sin(a) * r, 0], 0, Math.PI);
    ring((a) => [0, y + up * Math.sin(a) * r, Math.cos(a) * r], 0, Math.PI);
  }
  for (const [x, z] of [
    [r, 0],
    [-r, 0],
    [0, r],
    [0, -r],
  ] as const) {
    edges.push(x, half, z, x, -half, z);
  }
  return new Float32Array(edges);
}

/** Lines in the world through a camera onto a 2D canvas. */
class Projector {
  readonly #matrix = new Matrix4();
  readonly #a = new Vector3();
  readonly #b = new Vector3();
  #near = 0.1;
  #width = 0;
  #height = 0;
  #view = new Matrix4();
  #projection = new Matrix4();

  constructor(readonly context: CanvasRenderingContext2D) {}

  look(camera: Camera & { near?: number }, width: number, height: number): void {
    camera.updateMatrixWorld();
    this.#view.copy(camera.matrixWorld).invert();
    this.#projection.copy(camera.projectionMatrix);
    this.#near = camera.near ?? 0.1;
    this.#width = width;
    this.#height = height;
  }

  /** Adds the edges near `centre` to the path; `place` puts them into the world. */
  edges(edges: Float32Array, place: Matrix4, centre: Vector3, reach: number): void {
    const [a, b] = [this.#a, this.#b];
    this.#matrix.multiplyMatrices(this.#view, place);
    // The centre in the edges' frame would need the inverse; the view's keeps distances too.
    const [cx, cy, cz] = centre.clone().applyMatrix4(this.#view).toArray();
    for (let i = 0; i + 6 <= edges.length; i += 6) {
      a.fromArray(edges, i).applyMatrix4(this.#matrix);
      b.fromArray(edges, i + 3).applyMatrix4(this.#matrix);
      const [mx, my, mz] = [(a.x + b.x) / 2 - cx, (a.y + b.y) / 2 - cy, (a.z + b.z) / 2 - cz];
      const half = a.distanceTo(b) / 2;
      if (Math.hypot(mx, my, mz) - half > reach) continue;
      this.#segment(a, b);
    }
  }

  /** A point's place on the canvas, null behind the camera. */
  point([x, y, z]: readonly [number, number, number]): [number, number] | null {
    const at = this.#a.set(x, y, z).applyMatrix4(this.#view);
    return at.z > -this.#near ? null : this.#screen(at);
  }

  #segment(a: Vector3, b: Vector3): void {
    const limit = -this.#near;
    if (a.z > limit && b.z > limit) return;
    if (a.z > limit) a.lerp(b, (a.z - limit) / (a.z - b.z));
    else if (b.z > limit) b.lerp(a, (b.z - limit) / (b.z - a.z));
    this.context.moveTo(...this.#screen(a));
    this.context.lineTo(...this.#screen(b));
  }

  #screen(at: Vector3): [number, number] {
    at.applyMatrix4(this.#projection);
    return [((at.x + 1) / 2) * this.#width, ((1 - at.y) / 2) * this.#height];
  }
}

const round = (value: number, digits = 2) => value.toFixed(digits);

/** What the player feels, in words. */
function lines(): string[] {
  const { velocity, grounded, climbing, contacts, stuck } = playerStatus;
  const touched = contacts
    .filter(({ solid, normal }) => solid !== "ground" || normal[1] < 0.7)
    .slice(0, 4)
    .map(
      ({ solid, model, height, depth, normal }) =>
        `touches ${model ?? solid} ${round(height)} m up, normal ${normal.map((n) => round(n, 1)).join(" ")}, ${round(depth * 100, 1)} cm deep`,
    );
  const last = stuck.at(-1);
  const pace = climbing ? Math.hypot(...velocity) : Math.hypot(velocity[0], velocity[2]);
  const how = climbing
    ? `climbing ${round((Math.acos(climbing[1]) * 180) / Math.PI, 0)}°`
    : grounded
      ? "standing"
      : "in the air";
  return [
    `${round(pace, 1)} m/s, ${how}`,
    ...touched,
    ...(last
      ? [
          `stuck ${stuck.length}×, last ${last.kind} at ${last.at.map((v) => round(v, 1)).join(" ")} (${last.against[0]?.model ?? last.against[0]?.solid ?? "nothing"})`,
        ]
      : []),
  ];
}

export function CollisionView() {
  const { world } = useRapier();
  const parent = useThree((state) => state.gl.domElement.parentElement);
  const canvas = useRef<HTMLCanvasElement | null>(null);
  const projector = useRef<Projector | null>(null);
  const capsule = useRef<Float32Array | null>(null);
  const shapes = useRef(new Map<number, { collider: RapierCollider; edges: Float32Array }>());

  useEffect(() => {
    if (!parent) return;
    const element = document.createElement("canvas");
    element.dataset.collisionView = "";
    element.style.cssText = "position:absolute;inset:0;width:100%;height:100%;pointer-events:none";
    parent.append(element);
    canvas.current = element;
    const context = element.getContext("2d");
    projector.current = context && new Projector(context);
    const cached = shapes.current;
    return () => {
      element.remove();
      cached.clear();
    };
  }, [parent]);

  // After the player moved the camera, beside the lane's own frame.
  useFrame(({ camera, size }) => {
    const element = canvas.current;
    const paint = projector.current;
    if (!element || !paint) return;
    const { context } = paint;
    if (!playerView.collision) {
      if (element.width > 0) element.width = 0;
      return;
    }
    if (element.width !== size.width || element.height !== size.height) {
      element.width = size.width;
      element.height = size.height;
    }
    context.clearRect(0, 0, size.width, size.height);
    paint.look(camera, size.width, size.height);
    context.lineWidth = 1;

    const centre = new Vector3(...playerStatus.position);
    const reach = { x: REACH, y: REACH, z: REACH };
    const place = new Matrix4();
    const turn = new Quaternion();
    const one = new Vector3(1, 1, 1);
    world.collidersWithAabbIntersectingAabb(centre, reach, (collider) => {
      if (collider.parent()?.isDynamic()) return true;
      let shape = shapes.current.get(collider.handle);
      // Handles are used again once a chunk's colliders are gone.
      if (!shape || shape.collider !== collider) {
        shape = { collider, edges: shapeEdges(collider.shape) };
        shapes.current.set(collider.handle, shape);
      }
      place.compose(
        new Vector3().copy(collider.translation()),
        turn.copy(collider.rotation() as Quaternion),
        one,
      );
      const { solid } = solidOf(collider);
      context.strokeStyle = COLOURS[solid];
      context.globalAlpha = solid === "ground" ? 0.35 : 0.8;
      context.beginPath();
      paint.edges(shape.edges, place, centre, solid === "ground" ? REACH / 2 : REACH);
      context.stroke();
      return true;
    });

    context.globalAlpha = 1;
    if (playerView.view === "behind") {
      capsule.current ??= capsuleEdges();
      context.strokeStyle = "#ffffff";
      context.beginPath();
      paint.edges(capsule.current, place.makeTranslation(centre), centre, REACH);
      context.stroke();
    }
    const dot = (at: readonly [number, number, number], colour: string, size: number) => {
      const point = paint.point(at);
      if (!point) return;
      context.fillStyle = colour;
      context.beginPath();
      context.arc(...point, size, 0, 2 * Math.PI);
      context.fill();
    };
    for (const { point } of playerStatus.contacts) dot(point, CONTACT, 4);
    for (const { at } of playerStatus.stuck) dot(at, "#f97316", 6);

    context.font = "12px ui-monospace, monospace";
    context.textAlign = "right";
    lines().forEach((line, i) => {
      const y = 24 + i * 16;
      context.fillStyle = "rgba(2, 6, 23, 0.7)";
      const width = context.measureText(line).width;
      context.fillRect(size.width - width - 22, y - 12, width + 12, 16);
      context.fillStyle = "#e2e8f0";
      context.fillText(line, size.width - 16, y);
    });
  });
  return null;
}
