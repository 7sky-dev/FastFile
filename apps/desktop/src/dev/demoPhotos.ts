// Made-up "photos" for the demo's previews: mountains at different times of day, drawn on a
// canvas, so no real pictures ship with the app.

interface Palette {
  sky: [string, string];
  far: string;
  near: string;
  sun: string;
}

const PALETTES: Palette[] = [
  { sky: ["#7cb7ea", "#d9ecfb"], far: "#7d8fa8", near: "#3e5163", sun: "#fff6d8" },
  { sky: ["#f59e6b", "#fde1b8"], far: "#b0687a", near: "#5b2f4a", sun: "#fff0c2" },
  { sky: ["#1e2b4f", "#5a5f9e"], far: "#3b4372", near: "#161c36", sun: "#f3f0ff" },
  { sky: ["#8fd3c7", "#eaf8f1"], far: "#5f9e8a", near: "#2c5d4d", sun: "#ffffff" },
  { sky: ["#c084fc", "#fbcfe8"], far: "#8b5fa8", near: "#4a2d63", sun: "#fff1f6" },
];

/** A 256×192 JPEG, base64-encoded like the previews the engine sends. */
export function demoPhoto(seed: number): string {
  const canvas = document.createElement("canvas");
  canvas.width = 256;
  canvas.height = 192;
  const context = canvas.getContext("2d");
  if (!context) return "";
  const palette = PALETTES[seed % PALETTES.length]!;
  const random = seeded(seed + 1);

  const sky = context.createLinearGradient(0, 0, 0, 192);
  sky.addColorStop(0, palette.sky[0]);
  sky.addColorStop(1, palette.sky[1]);
  context.fillStyle = sky;
  context.fillRect(0, 0, 256, 192);

  context.fillStyle = palette.sun;
  context.beginPath();
  context.arc(60 + random() * 140, 40 + random() * 30, 14 + random() * 8, 0, Math.PI * 2);
  context.fill();

  ridge(context, palette.far, 95, 45, random);
  ridge(context, palette.near, 135, 35, random);
  return canvas.toDataURL("image/jpeg", 0.8).split(",")[1] ?? "";
}

function ridge(context: CanvasRenderingContext2D, color: string, base: number, height: number, random: () => number) {
  context.fillStyle = color;
  context.beginPath();
  context.moveTo(0, 192);
  for (let x = 0; x <= 256; x += 32) context.lineTo(x, base - random() * height);
  context.lineTo(256, 192);
  context.fill();
}

function seeded(seed: number) {
  let state = seed * 2654435761;
  return () => {
    state = (state * 1103515245 + 12345) % 2147483648;
    return state / 2147483648;
  };
}
