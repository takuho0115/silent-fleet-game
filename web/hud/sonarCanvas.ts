/** ソナーウォーターフォール。フェーズ1は雑音のノイズ表示と、ping の瞬間の線だけ。 */
export class SonarWaterfall {
  private readonly g: CanvasRenderingContext2D;
  private noise = 0.2;
  private pingRows = 0;
  private timer: number | null = null;

  constructor(private readonly canvas: HTMLCanvasElement) {
    const g: CanvasRenderingContext2D | null = canvas.getContext("2d");
    if (!g) throw new Error("2d コンテキストを取得できない");
    this.g = g;
    g.fillStyle = "#010507";
    g.fillRect(0, 0, canvas.width, canvas.height);
  }

  setNoise(noise: number): void {
    this.noise = noise;
  }

  ping(): void {
    this.pingRows = 2;
  }

  start(): void {
    if (this.timer !== null) return;
    this.timer = window.setInterval(() => this.step(), 80);
  }

  private step(): void {
    const w: number = this.canvas.width;
    this.g.drawImage(this.canvas, 0, 1);
    const row: ImageData = this.g.createImageData(w, 1);
    const base: number = 12 + this.noise * 70;
    for (let x = 0; x < w; x++) {
      const v: number = this.pingRows > 0 ? 255 : Math.min(255, base * (0.4 + Math.random() * 1.2));
      const i: number = x * 4;
      row.data[i] = this.pingRows > 0 ? v : v * 0.25;
      row.data[i + 1] = v;
      row.data[i + 2] = v * 0.8;
      row.data[i + 3] = 255;
    }
    if (this.pingRows > 0) this.pingRows -= 1;
    this.g.putImageData(row, 0, 0);
  }
}
