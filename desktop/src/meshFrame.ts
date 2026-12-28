import type { DecodedRender, RenderMeta } from "./types";

export function decodeMeshFrame(buffer: ArrayBuffer): DecodedRender {
  const view = new DataView(buffer);
  const magic =
    String.fromCharCode(view.getUint8(0)) +
    String.fromCharCode(view.getUint8(1)) +
    String.fromCharCode(view.getUint8(2)) +
    String.fromCharCode(view.getUint8(3));
  if (magic !== "OCAD") {
    throw new Error(`Invalid binary mesh frame magic: ${magic}`);
  }

  const metaLen = view.getUint32(4, true);
  const vertexCount = view.getUint32(8, true);
  const triangleCount = view.getUint32(12, true);

  const metaBytes = new Uint8Array(buffer, 16, metaLen);
  const metaJson = new TextDecoder("utf-8").decode(metaBytes);
  const meta = JSON.parse(metaJson) as RenderMeta;

  const unalignedEnd = 16 + metaLen;
  const pad = (4 - (unalignedEnd % 4)) % 4;
  const positionsOffset = unalignedEnd + pad;
  const indicesOffset = positionsOffset + vertexCount * 3 * 4;

  const positions = new Float32Array(buffer, positionsOffset, vertexCount * 3);
  const indices = new Uint32Array(buffer, indicesOffset, triangleCount * 3);

  return { meta, positions, indices };
}
