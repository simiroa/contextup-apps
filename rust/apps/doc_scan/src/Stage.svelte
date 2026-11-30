<script lang="ts">
  // The picture well. Edit mode draws the photo with its four corner handles; preview mode the
  // corrected page with the signature on it. Dragging only redraws the canvas, so nothing waits
  // for the image code. Wheel zooms at the cursor, middle button (or empty space) pans,
  // double-click fits.
  import { clamp, copyQuad, signatureRect, type Point, type Quad } from './geometry';

  type Placement = { x: number; y: number; scale: number; opacity: number; blend: 'multiply' | 'darken' | 'normal' };
  type Box = { x: number; y: number; w: number; h: number };
  type View = { zoom: number; panX: number; panY: number };
  type Mode = 'edit' | 'preview';

  let {
    mode,
    picture,
    turns,
    corners,
    valid,
    page,
    pageSize,
    signature,
    placement,
    label,
    emptyText,
    emptyHint,
    busyText,
    busy,
    onopen,
    onbegin,
    oncorners,
    onplacement,
    onend,
    onzoom,
  }: {
    mode: Mode;
    /** The photo at preview size, not turned. */
    picture: ImageBitmap | null;
    turns: number;
    corners: Quad;
    valid: boolean;
    /** The corrected page at preview size, without the signature. */
    page: ImageBitmap | null;
    /** The page's size in pixels of the full picture; null when the corners do not make one. */
    pageSize: { width: number; height: number } | null;
    signature: { bitmap: ImageBitmap; width: number; height: number } | null;
    placement: Placement;
    label: string;
    emptyText: string;
    emptyHint: string;
    busyText: string;
    busy: boolean;
    onopen: () => void;
    onbegin: () => void;
    oncorners: (corners: Quad) => void;
    onplacement: (patch: Partial<Placement>) => void;
    onend: () => void;
    onzoom: (percent: number) => void;
  } = $props();

  const PADDING = 0.06;
  const HANDLE = 9;
  const HIT = 18;
  const SIGNATURE_HIT = 12;

  let well = $state<HTMLDivElement | null>(null);
  let canvas = $state<HTMLCanvasElement | null>(null);
  let size = $state({ w: 0, h: 0, dpr: 1 });
  let views = $state<Record<Mode, View>>({ edit: { zoom: 1, panX: 0, panY: 0 }, preview: { zoom: 1, panX: 0, panY: 0 } });
  let cursor = $state('default');

  type Drag =
    | { kind: 'corner'; index: number; offset: Point }
    | { kind: 'move'; offset: Point }
    | { kind: 'resize' }
    | { kind: 'pan'; from: Point; view: View };
  let drag = $state.raw<Drag | null>(null);

  $effect(() => {
    if (!well) return;
    const measure = () => (size = { w: well!.clientWidth, h: well!.clientHeight, dpr: window.devicePixelRatio || 1 });
    const observer = new ResizeObserver(measure);
    observer.observe(well);
    measure();
    return () => observer.disconnect();
  });

  $effect(() => onzoom(Math.round(views[mode].zoom * 100)));

  /** The picture's size as drawn (turned in edit mode, the page in preview mode). */
  function content(): { width: number; height: number } | null {
    if (mode === 'preview') return page && pageSize;
    if (!picture) return null;
    return turns % 2 ? { width: picture.height, height: picture.width } : { width: picture.width, height: picture.height };
  }

  /** Where the picture lies on the canvas, in CSS pixels. */
  function box(): Box | null {
    const c = content();
    if (!c || !size.w || !size.h) return null;
    const view = views[mode];
    const fit = Math.min((size.w * (1 - PADDING * 2)) / c.width, (size.h * (1 - PADDING * 2)) / c.height);
    const w = c.width * fit * view.zoom;
    const h = c.height * fit * view.zoom;
    return { x: size.w / 2 + view.panX - w / 2, y: size.h / 2 + view.panY - h / 2, w, h };
  }

  const toScreen = ([x, y]: Point, b: Box): Point => [b.x + x * b.w, b.y + y * b.h];

  function signatureBox(b: Box): Box | null {
    if (mode !== 'preview' || !signature || !pageSize) return null;
    const r = signatureRect(pageSize, signature, placement.x, placement.y, placement.scale);
    const k = b.w / pageSize.width;
    const v = b.h / pageSize.height;
    return { x: b.x + r.left * k, y: b.y + r.top * v, w: r.width * k, h: r.height * v };
  }

  const cornersOf = (b: Box): Point[] => [
    [b.x, b.y],
    [b.x + b.w, b.y],
    [b.x, b.y + b.h],
    [b.x + b.w, b.y + b.h],
  ];

  // ---------------------------------------------------------------- zoom

  export function zoomBy(factor: number, at?: Point) {
    const view = views[mode];
    const zoom = clamp(view.zoom * factor, 0.25, 10);
    const r = zoom / view.zoom;
    const [x, y] = at ?? [size.w / 2, size.h / 2];
    // The point under the cursor stays where it is.
    views[mode] = {
      zoom,
      panX: (x - size.w / 2) * (1 - r) + view.panX * r,
      panY: (y - size.h / 2) * (1 - r) + view.panY * r,
    };
  }

  export function fit() {
    views[mode] = { zoom: 1, panX: 0, panY: 0 };
  }

  export function resetViews() {
    views = { edit: { zoom: 1, panX: 0, panY: 0 }, preview: { zoom: 1, panX: 0, panY: 0 } };
  }

  // ---------------------------------------------------------------- pointer

  const point = (e: PointerEvent | WheelEvent | MouseEvent): Point => {
    const r = canvas!.getBoundingClientRect();
    return [e.clientX - r.left, e.clientY - r.top];
  };
  const near = (a: Point, b: Point, limit: number) => Math.hypot(a[0] - b[0], a[1] - b[1]) <= limit;

  /** What a press at `p` would grab. */
  function grab(p: Point): Drag | null {
    const b = box();
    if (!b) return null;
    if (mode === 'edit') {
      let best: { index: number; distance: number } | null = null;
      corners.forEach((corner, index) => {
        const s = toScreen(corner, b);
        const distance = Math.hypot(s[0] - p[0], s[1] - p[1]);
        if (distance <= HIT && (!best || distance < best.distance)) best = { index, distance };
      });
      const hit = best as { index: number } | null;
      if (!hit) return null;
      const s = toScreen(corners[hit.index], b);
      // Keep the grab offset so the corner does not jump to the cursor.
      return { kind: 'corner', index: hit.index, offset: [s[0] - p[0], s[1] - p[1]] };
    }
    const s = signatureBox(b);
    if (!s) return null;
    if (cornersOf(s).some((c) => near(c, p, SIGNATURE_HIT))) return { kind: 'resize' };
    if (p[0] >= s.x && p[0] <= s.x + s.w && p[1] >= s.y && p[1] <= s.y + s.h) {
      return { kind: 'move', offset: [s.x + s.w / 2 - p[0], s.y + s.h / 2 - p[1]] };
    }
    return null;
  }

  const cursorFor = (what: Drag | null, p: Point) => {
    if (what?.kind === 'corner') return 'grab';
    if (what?.kind === 'move') return 'move';
    if (what?.kind === 'resize') {
      const s = signatureBox(box()!)!;
      const left = p[0] < s.x + s.w / 2;
      const top = p[1] < s.y + s.h / 2;
      return left === top ? 'nwse-resize' : 'nesw-resize';
    }
    return 'default';
  };

  function down(e: PointerEvent) {
    if (!picture) {
      if (e.button === 0 && !busy) onopen();
      return;
    }
    if (e.button !== 0 && e.button !== 1) return;
    e.preventDefault();
    const p = point(e);
    const what = e.button === 0 ? grab(p) : null;
    // An empty spot pans, like the middle button.
    drag = what ?? { kind: 'pan', from: p, view: { ...views[mode] } };
    canvas!.setPointerCapture(e.pointerId);
    if (drag.kind !== 'pan') onbegin();
    cursor = drag.kind === 'pan' || drag.kind === 'corner' ? 'grabbing' : cursorFor(drag, p);
  }

  function move(e: PointerEvent) {
    const p = point(e);
    if (!drag) {
      cursor = picture ? cursorFor(grab(p), p) : 'pointer';
      return;
    }
    if (drag.kind === 'pan') {
      views[mode] = { ...drag.view, panX: drag.view.panX + p[0] - drag.from[0], panY: drag.view.panY + p[1] - drag.from[1] };
      return;
    }
    const b = box();
    if (!b) return;
    if (drag.kind === 'corner') {
      const next = copyQuad(corners);
      next[drag.index] = [clamp((p[0] + drag.offset[0] - b.x) / b.w, 0, 1), clamp((p[1] + drag.offset[1] - b.y) / b.h, 0, 1)];
      oncorners(next);
    } else if (drag.kind === 'move') {
      onplacement({
        x: clamp((p[0] + drag.offset[0] - b.x) / b.w, 0, 1),
        y: clamp((p[1] + drag.offset[1] - b.y) / b.h, 0, 1),
      });
    } else {
      const s = signatureBox(b);
      if (!s || !signature) return;
      const aspect = signature.height / signature.width;
      const dx = Math.abs(p[0] - (s.x + s.w / 2));
      const dy = Math.abs(p[1] - (s.y + s.h / 2));
      const width = 2 * Math.max(dx, dy / Math.max(aspect, 1e-6));
      onplacement({ scale: clamp(width / b.w, 0.05, 1.5) });
    }
  }

  function up(e: PointerEvent) {
    if (!drag) return;
    if (drag.kind !== 'pan') onend();
    drag = null;
    const p = point(e);
    cursor = cursorFor(grab(p), p);
  }

  function wheel(e: WheelEvent) {
    if (!picture) return;
    e.preventDefault();
    zoomBy(clamp(Math.pow(1.15, -e.deltaY / 100), 1 / 1.5, 1.5), point(e));
  }

  function double(e: MouseEvent) {
    if (picture && !grab(point(e))) fit();
  }

  // ---------------------------------------------------------------- drawing

  function drawTurned(ctx: CanvasRenderingContext2D, image: ImageBitmap, b: Box) {
    ctx.save();
    ctx.translate(b.x + b.w / 2, b.y + b.h / 2);
    ctx.rotate((turns * Math.PI) / 2);
    const [w, h] = turns % 2 ? [b.h, b.w] : [b.w, b.h];
    ctx.drawImage(image, -w / 2, -h / 2, w, h);
    ctx.restore();
  }

  function outline(ctx: CanvasRenderingContext2D, points: Point[]) {
    ctx.beginPath();
    points.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
    ctx.closePath();
    ctx.stroke();
  }

  /** A magnified view of the corner being dragged, which the pointer itself hides. */
  function loupe(ctx: CanvasRenderingContext2D, b: Box, index: number, colour: string) {
    const radius = Math.min(70, size.w / 6, size.h / 5);
    const [sx, sy] = toScreen(corners[index], b);
    const onLeft = sx < size.w / 2 && sy < size.h / 2;
    const centre: Point = [onLeft ? size.w - radius - 12 : radius + 12, radius + 12];
    const turnedWidth = turns % 2 ? picture!.height : picture!.width;
    // At least three times the view, and never below one preview pixel per screen pixel.
    const times = Math.max(3, turnedWidth / b.w);
    const big: Box = {
      x: centre[0] - corners[index][0] * b.w * times,
      y: centre[1] - corners[index][1] * b.h * times,
      w: b.w * times,
      h: b.h * times,
    };
    ctx.save();
    ctx.beginPath();
    ctx.arc(centre[0], centre[1], radius, 0, Math.PI * 2);
    ctx.fillStyle = '#000';
    ctx.fill();
    ctx.clip();
    drawTurned(ctx, picture!, big);
    ctx.strokeStyle = colour;
    ctx.lineWidth = 1;
    for (const other of [(index + 1) % 4, (index + 3) % 4]) {
      ctx.beginPath();
      ctx.moveTo(centre[0], centre[1]);
      ctx.lineTo(...toScreen(corners[other], big));
      ctx.stroke();
    }
    ctx.beginPath();
    ctx.arc(centre[0], centre[1], 4, 0, Math.PI * 2);
    ctx.stroke();
    ctx.restore();
    ctx.beginPath();
    ctx.arc(centre[0], centre[1], radius, 0, Math.PI * 2);
    ctx.strokeStyle = colour;
    ctx.lineWidth = 2;
    ctx.stroke();
  }

  function draw() {
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const { w, h, dpr } = size;
    const width = Math.round(w * dpr);
    const height = Math.round(h * dpr);
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    ctx.imageSmoothingQuality = 'high';
    const b = box();
    if (!b || !picture) return;
    const style = getComputedStyle(canvas);
    const accent = style.getPropertyValue('--accent').trim();
    const onAccent = style.getPropertyValue('--on-accent').trim();
    const error = style.getPropertyValue('--error').trim();

    if (mode === 'edit') {
      drawTurned(ctx, picture, b);
      const points = corners.map((c) => toScreen(c, b));
      const colour = valid ? accent : error;
      ctx.strokeStyle = colour;
      ctx.lineWidth = 2;
      outline(ctx, points);
      const active = drag?.kind === 'corner' ? drag.index : -1;
      points.forEach(([x, y], i) => {
        ctx.beginPath();
        ctx.arc(x, y, HANDLE, 0, Math.PI * 2);
        ctx.globalAlpha = i === active ? 0.35 : 0.8;
        ctx.fillStyle = colour;
        ctx.fill();
        ctx.globalAlpha = 1;
        ctx.strokeStyle = onAccent;
        ctx.stroke();
      });
      if (active >= 0) loupe(ctx, b, active, colour);
      return;
    }

    if (!page) return;
    ctx.drawImage(page, b.x, b.y, b.w, b.h);
    const s = signatureBox(b);
    if (!s || !signature) return;
    ctx.save();
    ctx.beginPath();
    ctx.rect(b.x, b.y, b.w, b.h);
    ctx.clip();
    ctx.globalAlpha = placement.opacity / 100;
    ctx.globalCompositeOperation = placement.blend === 'normal' ? 'source-over' : placement.blend;
    ctx.drawImage(signature.bitmap, s.x, s.y, s.w, s.h);
    ctx.restore();
    ctx.save();
    ctx.strokeStyle = accent;
    ctx.lineWidth = 1;
    ctx.setLineDash([5, 4]);
    ctx.strokeRect(s.x, s.y, s.w, s.h);
    ctx.setLineDash([]);
    ctx.fillStyle = accent;
    ctx.strokeStyle = onAccent;
    for (const [x, y] of cornersOf(s)) {
      ctx.fillRect(x - 5, y - 5, 10, 10);
      ctx.strokeRect(x - 5, y - 5, 10, 10);
    }
    ctx.restore();
  }

  $effect(draw);
</script>

<div class="well" class:editing={mode === 'edit' && picture} bind:this={well}>
  <canvas bind:this={canvas} aria-label={label} style:cursor={picture ? cursor : 'pointer'} onpointerdown={down} onpointermove={move}
    onpointerup={up} onpointercancel={up} onwheel={wheel} ondblclick={double} oncontextmenu={(e) => e.preventDefault()}></canvas>
  {#if busy}
    <div class="overlay" role="status">{busyText}</div>
  {:else if !picture}
    <div class="overlay"><div>{emptyText}</div><div class="muted">{emptyHint}</div></div>
  {/if}
</div>

<style>
  .well {
    flex: 1;
    min-width: 0;
    min-height: 0;
    position: relative;
    overflow: hidden;
    background: var(--inset-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
  }
  /* 1.0.3 marked edit mode with a dashed accent edge. */
  .editing {
    border: 1px dashed var(--accent);
  }
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    touch-action: none;
  }
  .overlay {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--inline-gap);
    padding: var(--group-padding);
    text-align: center;
    color: var(--text-secondary);
    pointer-events: none;
  }
</style>
