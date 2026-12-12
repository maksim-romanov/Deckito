const SAMPLES = 40;
const COMMON_RATES = [30, 48, 50, 60, 72, 75, 90, 100, 120, 144, 165, 240];

export function nearestCommonRate(measuredHertz: number): number {
  return COMMON_RATES.reduce((best, rate) =>
    Math.abs(rate - measuredHertz) < Math.abs(best - measuredHertz) ? rate : best,
  );
}

/** Measures how often the screen really refreshes; resolves to the nearest common rate. */
export function measureRefreshRate(): Promise<number> {
  return new Promise((resolve) => {
    const gaps: number[] = [];
    let last = 0;
    const sample = (now: number): void => {
      if (last) gaps.push(now - last);
      last = now;
      if (gaps.length < SAMPLES) {
        requestAnimationFrame(sample);
        return;
      }
      gaps.sort((first, second) => first - second);
      resolve(nearestCommonRate(1000 / (gaps[Math.floor(gaps.length / 2)] ?? 16.7)));
    };
    requestAnimationFrame(sample);
  });
}
