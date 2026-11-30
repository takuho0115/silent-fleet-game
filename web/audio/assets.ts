export function startsWithAscii(buf: ArrayBuffer, magic: string): boolean {
  if (buf.byteLength < magic.length) return false;
  const head: Uint8Array = new Uint8Array(buf, 0, magic.length);
  for (let i = 0; i < magic.length; i++) {
    if (head[i] !== magic.charCodeAt(i)) return false;
  }
  return true;
}

/**
 * アセットを取得する。404・ネットワーク失敗・先頭バイトの不一致は null。
 * Vite の dev サーバーは存在しないパスにも index.html を 200 で返すので、
 * ステータスだけでは「無い」を判定できず、先頭バイトで中身を確かめる。
 */
export async function fetchBinary(url: string, magic: string): Promise<ArrayBuffer | null> {
  try {
    const res: Response = await fetch(url);
    if (!res.ok) return null;
    const buf: ArrayBuffer = await res.arrayBuffer();
    return startsWithAscii(buf, magic) ? buf : null;
  } catch {
    return null;
  }
}
