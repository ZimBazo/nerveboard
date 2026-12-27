// Один цикл для основного и временного блика под указателем.
window.NBPrism = (() => {
  const root = document.getElementById('content');
  const home = 43,
    deg = Math.PI / 180,
    margin = 18,
    r = 7,
    arc = (r * Math.PI) / 2;
  const lights = new Map();
  let background = null,
    backgroundVisible = false;
  let active = null,
    pointed = null,
    contact = null,
    dragging = false;
  let frame = 0,
    phase = 0,
    phaseTime = null,
    paused = true;
  // Спектр по обе стороны светлого центра с шагом 30 градусов.
  const stops = [
    '687bed 3a9af6 81dbff c8f6ff ffe5c7 ffb58f ff9c82 ef779a',
    '5575ef 7564e2 b392ff e1dbff fff4d1 f5d48b e6ca86 88cfae',
    '7660ce 904ce6 c498ff edddff d2fff7 96eee7 51d9ce 429fca',
    '9b62d3 d55da8 ffa2ca ffe0ee dbf2ff 91ceff 699fff 6872e8',
    'b866c5 e46494 ff9ba5 ffe0e1 dae6ff 96bcff 748efc 8962de',
    'ca648f ec796b ffb285 ffe1cd e2deff b2adff 9084ff 7761d3',
    'ed7f69 efa24c ffd384 ffefd4 f2e1ff cfafff b58afa 8160df',
    'cc8d5c e0b46c f1e6ab fff7dd ffe0fa ebaae9 d48ddc 8b67d0',
    '48a3bc 4abfa8 94e8c3 ddfff0 ffe2ee ffaacb ec79ab b45baf',
    '497edb 36b0c7 6de3de d3fffb ffe4dc ffaf9c f68085 c76299',
    '5666d3 4c86ea 87ccff d7f5ff ffe1dd ffaaac f489a5 d05fb0',
    '7562d5 4976ed 72c6ff ceeeff ffe2d6 ffb3a5 ff908a e56392'
  ].map((row) => row.split(' ').map((hex) => rgb('#' + hex)));

  function palette(degrees) {
    const u = (((degrees % 360) + 360) % 360) / 30;
    const i = Math.floor(u),
      t = u - i;
    const at = (offset) => stops[(i + offset + stops.length) % stops.length];
    const prev = at(-1),
      from = at(0),
      to = at(1),
      next = at(2);
    // Кубическая интерполяция сохраняет плавность на стыке 360° и 0°.
    return from.map(
      (base, k) =>
        '#' +
        base
          .map((b, c) => {
            const a = prev[k][c],
              d = to[k][c],
              e = next[k][c];
            const v = b + 0.5 * t * (d - a + t * (2 * a - 5 * b + 4 * d - e + t * (3 * (b - d) + e - a)));
            const channel = Math.max(0, Math.min(255, v));
            return Math.round(channel).toString(16).padStart(2, '0');
          })
          .join('')
    );
  }

  function rgb(hex) {
    return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  }
  function createLight(card) {
    const canvas = document.createElement('canvas');
    canvas.className = 'prism-light';
    canvas.setAttribute('aria-hidden', 'true');
    card.appendChild(canvas);
    const light = canvas.getContext('2d');
    let last = 0,
      lastPaint = 0,
      angle = home,
      target = home,
      rest = 1,
      atHome = true;
    let charge = 0,
      held = false,
      w = 0,
      h = 0,
      scale = 1,
      direction = null;
    let topRun, sideRun, half, rayLimit;
    // Отсчёт идёт по часовой стрелке от начала верхней грани, включая четыре скругления.
    function point(s, inset = 0) {
      const perimeter = 2 * half;
      s = ((s % perimeter) + perimeter) % perimeter;
      const flip = s >= half;
      if (flip) s -= half;
      let x, y;
      if (s < topRun) {
        x = r + s;
        y = inset;
      } else if (s < topRun + arc) {
        const t = (s - topRun) / r;
        x = w - r + (r - inset) * Math.sin(t);
        y = r - (r - inset) * Math.cos(t);
      } else if (s < topRun + arc + sideRun) {
        x = w - inset;
        y = r + s - topRun - arc;
      } else {
        const t = (s - topRun - arc - sideRun) / r;
        x = w - r + (r - inset) * Math.cos(t);
        y = h - r + (r - inset) * Math.sin(t);
      }
      return flip ? [w - x, h - y] : [x, y];
    }
    function hit(degrees) {
      const dx = Math.sin(degrees * deg),
        dy = -Math.cos(degrees * deg);
      const u = Math.abs(dx),
        v = Math.abs(dy),
        a = topRun / 2,
        b = sideRun / 2;
      let s;
      if ((u * h) / 2 <= v * a) s = a + (u * h) / (2 * v);
      else if ((v * w) / 2 <= u * b) s = topRun + arc + b - (v * w) / (2 * u);
      else {
        const cross = a * v - b * u;
        const t = a * u + b * v + Math.sqrt(Math.max(0, r * r - cross * cross));
        s = topRun + r * Math.atan2(t * u - a, t * v - b);
      }
      if (dy > 0) s = 2 * topRun + 2 * arc + sideRun - s;
      if (dx < 0) s = topRun - s;
      return (s + 2 * half) % (2 * half);
    }
    function ray(ctx, s, span, inset, width, opacity, colors, split = 0) {
      if (opacity <= 0) return;
      const [x, y] = point(s, inset),
        [endX, endY] = point(s + span, inset);
      const gx = endX - x,
        gy = endY - y,
        d = gx * gx + gy * gy;
      const ramp = ctx.createLinearGradient(x, y, endX, endY);
      for (const [fraction, color] of colors) {
        const [tx, ty] = point(s + span * fraction, inset);
        const position = ((tx - x) * gx + (ty - y) * gy) / d;
        ramp.addColorStop(Math.max(0, Math.min(1, position)), color);
      }
      ctx.beginPath();
      ctx.moveTo(x, y);
      const count = Math.ceil(Math.abs(span) / 1.25);
      for (let i = 1; i <= count; i++) {
        const t = i / count;
        ctx.lineTo(...point(s + span * t, inset + split * 4 * t * (1 - t)));
      }
      ctx.strokeStyle = ramp;
      ctx.lineWidth = width;
      ctx.globalAlpha = Math.min(1, opacity);
      ctx.stroke();
    }
    function taper(colors, span) {
      const length = Math.abs(span);
      const stops = [
        [0, colors[1][1].slice(0, 7) + '00'],
        [2 / length, colors[1][1].slice(0, 7) + '00']
      ];
      for (const [fraction, color] of colors.slice(1)) {
        const d = fraction * length;
        if (d <= 2) continue;
        if (d >= 13) {
          stops.push([fraction, color]);
          continue;
        }
        const t = (d - 2) / 11;
        const alpha = parseInt(color.slice(7) || 'ff', 16) * t * t * (3 - 2 * t);
        stops.push([fraction, color.slice(0, 7) + Math.round(alpha).toString(16).padStart(2, '0')]);
      }
      return stops;
    }
    // Привязываем пиксели к кромке один раз при смене размера.
    let surface;
    function mapRim() {
      const { width, height } = canvas;
      const image = light.createImageData(width, height);
      const index = [],
        along = [],
        across = [];
      for (let iy = 0; iy < height; iy++) {
        const y = (iy + 0.5) / scale - margin;
        const v = Math.abs(y - h / 2) - sideRun / 2;
        for (let ix = 0; ix < width; ix++) {
          const x = (ix + 0.5) / scale - margin;
          const u = Math.abs(x - w / 2) - topRun / 2;
          if (Math.max(u, v) < -8) continue;
          let s, n;
          if (u > 0 && v > 0) {
            n = r - Math.hypot(u, v);
            s = topRun + r * Math.atan2(u, v);
            if (y > h / 2) s = 2 * topRun + 2 * arc + sideRun - s;
            if (x < w / 2) s = topRun - s;
          } else if (v >= u) {
            n = r - v;
            s = y < h / 2 ? x - r : half + w - r - x;
          } else {
            n = r - u;
            s = topRun + arc + (x > w / 2 ? y - r : half + h - r - y);
          }
          if (n < -15 || n > 15) continue;
          index.push(4 * (iy * width + ix));
          along.push(s < 0 ? s + 2 * half : s);
          across.push(Math.abs(n - 0.72));
        }
      }
      surface = {
        image,
        index: Uint32Array.from(index),
        along: Float32Array.from(along),
        across: Float32Array.from(across),
        samples: new Uint32Array(index.length * 2),
        count: 0
      };
    }
    function ribbon(s, a, b, pinch, power, halo, colors, geometry) {
      const { image, index, along, across, samples } = surface;
      const base = image.data;
      const positions = [
        [a, 0, 0],
        [a * 0.73, 0, 0.77],
        [a * 0.49, 1, 0.99],
        [a * 0.24, 2, 1],
        [a * 0.061, 3, 1],
        [0, 8, 1],
        [b * 0.11, 4, 1],
        [b * 0.29, 5, 1],
        [b * 0.44, 6, 1],
        [b * 0.71, 7, 0.83],
        [b, 7, 0]
      ].map(([d, i, alpha]) => (i === 8 ? [d, 250, 249, 249, alpha] : [d, ...rgb(colors[i]), alpha]));
      const start = Math.floor(a * 4),
        end = Math.ceil(b * 4);
      const ramp = new Float32Array(7 * (end - start + 1));
      const reach = 12 - 2 * pinch + 2 * charge;
      let j = 0;
      for (let q = start; q <= end; q++) {
        const distance = Math.max(a, Math.min(b, q / 4));
        while (j < positions.length - 2 && distance > positions[j + 1][0]) j++;
        const from = positions[j],
          to = positions[j + 1],
          t = (distance - from[0]) / (to[0] - from[0]);
        const k = (q - start) * 7;
        for (let c = 0; c < 4; c++) ramp[k + c] = from[c + 1] + (to[c + 1] - from[c + 1]) * t;
        if (!geometry) continue;
        const swell = Math.exp(-0.5 * (distance / reach) ** 2);
        ramp[k + 3] *= Math.min(1, 0.89 * power + 0.25 * swell);
        ramp[k + 4] = 0.78 + 0.08 * charge + (0.59 + 0.15 * charge) * swell;
        ramp[k + 5] = Math.min(0.76, halo * (0.22 + 0.21 * swell));
        ramp[k + 6] = 1 / (2 * (2.35 + 1.18 * swell + 0.32 * charge) ** 2);
      }
      // При смене оттенка сохраняем координаты и прозрачность пикселей.
      if (!geometry) {
        for (let i = 0; i < surface.count; i += 2) {
          const p = samples[i],
            k = samples[i + 1];
          base[p] = ramp[k];
          base[p + 1] = ramp[k + 1];
          base[p + 2] = ramp[k + 2];
        }
        light.putImageData(image, 0, 0);
        return;
      }
      base.fill(0);
      surface.count = 0;
      const aa = 0.49 / scale + 0.11;
      for (let i = 0; i < index.length; i++) {
        let d = along[i] - s;
        if (d > half) d -= 2 * half;
        if (d < -half) d += 2 * half;
        if (d < a || d > b) continue;
        const k = (Math.round(d * 4) - start) * 7,
          n = across[i];
        const t = Math.min(1, Math.max(0, (ramp[k + 4] + aa - n) / (2 * aa)));
        const core = t * t * (3 - 2 * t);
        const haze = ramp[k + 5] * Math.exp(-n * n * ramp[k + 6]);
        const p = index[i];
        samples[surface.count++] = p;
        samples[surface.count++] = k;
        base[p] = ramp[k];
        base[p + 1] = ramp[k + 1];
        base[p + 2] = ramp[k + 2];
        base[p + 3] = 255 * ramp[k + 3] * (core + (1 - core) * haze);
      }
      light.putImageData(image, 0, 0);
    }
    function bevel(ctx, s, a, b, power, halo, colors) {
      const [violet, blue, cold, ice, champagne, , , rose] = colors;
      ctx.setTransform(scale, 0, 0, scale, margin * scale, margin * scale);
      const ring = [
        [0, '#ffffff'],
        [0.1, ice],
        [0.32, cold + 'd5'],
        [1, blue + '00']
      ];
      const reflection = [
        [0, '#ffffff'],
        [0.18, champagne],
        [0.44, rose + '9a'],
        [1, rose + '00']
      ];
      ctx.globalCompositeOperation = 'lighter';
      ray(ctx, s + half, Math.min(rayLimit, 36), 0.65, 1, 0.32 * power, ring);
      ray(ctx, s + half, -22, 0.65, 1, 0.28 * power, reflection);
      ray(ctx, s + half, 22, 0.85, 4, 0.055 * halo, ring);
      ctx.globalCompositeOperation = 'source-over';
      ray(
        ctx,
        s - 2,
        a * 0.73,
        1.72,
        0.86,
        0.74 * power,
        [
          [0, ice + '00'],
          [0.17, ice],
          [0.44, cold],
          [0.74, violet + '9e'],
          [1, blue + '00']
        ],
        1.15
      );
      ray(
        ctx,
        s + 1,
        b * 0.78,
        1.7,
        0.83,
        0.84 * power,
        [
          [0, champagne + '00'],
          [0.2, champagne],
          [0.43, rose],
          [0.76, rose + '98'],
          [1, rose + '00']
        ],
        1.22
      );
      ray(ctx, s, a * 0.75, 0.27, 0.55, 0.52 * power, taper(ring, a * 0.75));
      ray(ctx, s, b * 0.68, 0.28, 0.56, 0.51 * power, taper(reflection, b * 0.68));
      ctx.globalAlpha = 1;
    }
    function paint(geometry = true) {
      if (!w || !h) return;
      const homeCorner = Math.atan2(topRun + Math.SQRT2 * r, sideRun + Math.SQRT2 * r) / deg;
      const actual = angle + rest * (homeCorner - home);
      const s = hit(actual);
      const offset = s % half;
      const distance = Math.min(
        Math.abs(offset - topRun - arc / 2),
        Math.abs(offset - half + arc / 2),
        offset + arc / 2
      );
      const edge = Math.min(1, distance / 48);
      const pinch = 1 - edge * edge * (3 - 2 * edge);
      const power = 0.83 + 0.17 * pinch + 0.08 * (1 - rest) + charge * 0.34;
      const halo = 0.78 + 0.22 * pinch + 0.23 * (1 - rest) + charge * 0.88;
      const length = 1 - 0.28 * pinch + 0.05 * charge;
      const a = -Math.min(rayLimit, 132 * length),
        b = Math.min(rayLimit, 82 * length);
      const colors = palette(actual + phase);
      ribbon(s, a, b, pinch, power, halo, colors, geometry);
      bevel(light, s, a, b, power, halo, colors);
    }
    function resize() {
      const box = card.getBoundingClientRect();
      if (!box.width || !box.height) return;
      // Длинные пользовательские описания не должны раздувать буфер до размеров всего документа.
      const pixelLimit = Math.sqrt(1500000 / ((box.width + 2 * margin) * (box.height + 2 * margin)));
      const density = Math.min(
        pixelLimit,
        8192 / (box.height + 2 * margin),
        Math.max(1, Math.min(3, window.devicePixelRatio || 1))
      );
      if (box.width === w && box.height === h && scale === density) return;
      // При изменении размеров сохраняем относительное положение на кромке.
      if (w && h && rest < 1 && (w !== box.width || h !== box.height)) {
        const next =
          Math.atan2((Math.sin(angle * deg) * box.width) / w, (Math.cos(angle * deg) * box.height) / h) / deg;
        angle += (((((next - angle) % 360) + 540) % 360) - 180) * (1 - rest);
      }
      w = box.width;
      h = box.height;
      scale = density;
      canvas.width = Math.ceil((w + 2 * margin) * scale);
      canvas.height = Math.ceil((h + 2 * margin) * scale);
      topRun = w - 2 * r;
      sideRun = h - 2 * r;
      // У узкого дня луч заканчивается до того, как огибает второй угол.
      rayLimit = (card.dataset?.day ? Math.min(topRun, sideRun) : sideRun) + arc;
      half = topRun + sideRun + 2 * arc;
      mapRim();
      if (direction) {
        target = Math.atan2(direction[0] * w, -direction[1] * h) / deg;
        request();
      }
      paint();
    }
    function advance(now) {
      const delta = ((((target - angle) % 360) + 540) % 360) - 180;
      const idle = atHome ? 1 : 0;
      if (Math.abs(delta) < 1e-9 && rest === idle && (held || !charge)) {
        last = 0;
        if (now - lastPaint >= 49) {
          paint(false);
          lastPaint = now;
        }
        return;
      }
      const dt = last ? Math.min(70, now - last) : 16;
      last = now;
      const follow = 1 - Math.exp(-dt / (atHome ? 102 : 58));
      angle += Math.abs(delta) < 0.12 ? delta : delta * follow;
      rest += (idle - rest) * follow;
      if (Math.abs(idle - rest) < 0.001) rest = idle;
      if (!held) charge *= Math.exp(-dt / 150);
      if (charge < 0.006) charge = 0;
      paint();
      lastPaint = now;
    }
    function aim(x, y, width, height) {
      const dx = x - 0.5,
        dy = y - 0.5;
      if (Math.hypot(dx * width, dy * height) < 9) return;
      direction = [dx, dy];
      atHome = false;
      target = Math.atan2(dx * width, -dy * height) / deg;
      request();
    }
    function power(on) {
      held = on;
      if (on) {
        charge = 1;
        paint();
      } else request();
    }
    function leave() {
      atHome = true;
      direction = null;
      target = home;
      power(false);
    }
    function reset() {
      atHome = true;
      direction = null;
      held = false;
      last = charge = 0;
      angle = target = home;
      rest = 1;
      paint();
      request();
    }
    resize();
    return { canvas, resize, advance, aim, power, leave, reset, visible: true };
  }

  function request() {
    if (!frame && !paused && lights.size) frame = requestAnimationFrame(tick);
  }
  function tick(now) {
    frame = 0;
    if (phaseTime !== null) phase = (phase + ((now - phaseTime) * 360) / 60000) % 360;
    phaseTime = now;
    for (const light of lights.values()) if (light.visible) light.advance(now);
    request();
  }
  function syncClock() {
    const stopped =
      document.hidden ||
      document.documentElement.dataset.motion !== 'on' ||
      Boolean(document.querySelector('dialog[open]'));
    background?.style.setProperty('--drift', !stopped && backgroundVisible ? 'running' : 'paused');
    paused = stopped || ![...lights.values()].some((light) => light.visible);
    if (paused) {
      cancelAnimationFrame(frame);
      frame = 0;
      phaseTime = null;
    } else request();
  }
  const visibility = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (entry.target === background) backgroundVisible = entry.isIntersecting;
      const light = lights.get(entry.target);
      if (light) light.visible = entry.isIntersecting;
    }
    syncClock();
  });
  const sizes = new ResizeObserver((entries) => {
    for (const entry of entries) lights.get(entry.target)?.resize();
  });
  function attach() {
    for (const [card, light] of lights) {
      if (card === active || card === pointed) continue;
      sizes.unobserve(card);
      visibility.unobserve(card);
      light.canvas.remove();
      lights.delete(card);
    }
    for (const card of [active, pointed]) {
      if (!card || lights.has(card)) continue;
      lights.set(card, createLight(card));
      sizes.observe(card);
      visibility.observe(card);
    }
    syncClock();
  }
  function syncLight(card) {
    const next = root.querySelector('.studio-background');
    if (background !== next) {
      if (background) visibility.unobserve(background);
      background = next;
      backgroundVisible = false;
      if (background) visibility.observe(background);
    }
    // При открытии задачи поверх обзора сохраняем подсветку недели или доски.
    card ??= root.querySelector('.studio-home [data-prism]');
    active?.classList.remove('prism-current');
    active = card;
    active?.classList.add('prism-current');
    if (pointed && !root.contains(pointed)) {
      pointed = contact = null;
      dragging = false;
    }
    attach();
  }
  function hitCard(e) {
    return e.target.closest?.('.task-kanban .task-row, .studio-week [data-day], .studio-board');
  }
  function hover(card) {
    if (pointed === card) return;
    if (pointed === active) lights.get(active)?.leave();
    pointed = card;
    attach();
  }
  function steer(e, down = false) {
    if (dragging || !e.isPrimary || document.hidden || document.documentElement.dataset.motion !== 'on') return;
    if (contact !== null && contact !== e.pointerId) return;
    if (e.pointerType === 'touch' && !down && contact === null) return;
    const card = hitCard(e);
    if (!card || (contact !== null && card !== pointed)) return;
    hover(card);
    const light = lights.get(card),
      box = card.getBoundingClientRect();
    if (box.width && box.height) {
      light.aim((e.clientX - box.left) / box.width, (e.clientY - box.top) / box.height, box.width, box.height);
    }
    if (down) {
      contact = e.pointerId;
      light.power(true);
    }
  }
  root.addEventListener('pointerover', (e) => steer(e));
  root.addEventListener('pointermove', (e) => steer(e));
  root.addEventListener('pointerdown', (e) => {
    if (e.button === 0) steer(e, true);
  });
  root.addEventListener('pointerout', (e) => {
    if (dragging || contact !== null || !pointed || e.isPrimary === false) return;
    if (pointed.contains(e.target) && !pointed.contains(e.relatedTarget)) hover(null);
  });
  function release(e) {
    if (dragging || contact === null || e.pointerId !== contact) return;
    contact = null;
    if (e.type === 'pointercancel' || e.pointerType === 'touch' || hitCard(e) !== pointed) hover(null);
    else lights.get(pointed)?.power(false);
  }
  window.addEventListener('pointerup', release, true);
  window.addEventListener('pointercancel', release, true);
  root.addEventListener('dragstart', (e) => {
    const card = hitCard(e);
    if (!card || paused) return;
    hover(card);
    dragging = true;
    lights.get(card).power(true);
  });
  function endDrag() {
    if (!dragging) return;
    dragging = false;
    contact = null;
    hover(null);
  }
  window.addEventListener('dragend', endDrag, true);
  window.addEventListener('drop', endDrag, true);

  function clearInput() {
    contact = null;
    dragging = false;
    hover(null);
    lights.get(active)?.reset();
    syncClock();
  }
  window.addEventListener('blur', clearInput);
  window.addEventListener('resize', () => {
    for (const light of lights.values()) light.resize();
  });
  document.addEventListener('visibilitychange', syncClock);
  document.addEventListener(
    'toggle',
    (e) => {
      if (e.target.matches('dialog')) clearInput();
    },
    true
  );
  document.addEventListener('close', syncClock, true);
  new MutationObserver(clearInput).observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['data-motion']
  });
  // Переход в другой раздел заменяет содержимое #content целиком.
  new MutationObserver(() => {
    if ((background && !background.isConnected) || [...lights.keys()].some((card) => !card.isConnected)) syncLight(null);
  }).observe(root, { childList: true });
  return syncLight;
})();
