export interface Base64DecodeOk {
  status: 'ok';
  bytes: Uint8Array;
  text: string;
  byteLength: number;
  isUrlSafe: boolean;
  isDataUri: boolean;
  paddingAdded: boolean;
  hasInvalidUtf8: boolean;
  hasBinaryBytes: boolean;
}

export type Base64DecodeResult =
  | { status: 'empty' }
  | Base64DecodeOk
  | { status: 'error'; message: string };

/** Defensive limit (1 MiB of Base64 characters) to keep synchronous decoding responsive. */
export const MAX_BASE64_INPUT_CHARS = 1_048_576;

const DATA_URI_BASE64_PREFIX = /^data:[^,\r\n]*;\s*base64,/i;
const VALID_BASE64_PATTERN = /^[A-Za-z0-9+/\-_=]+$/;

const UTF8_STRICT_DECODER = new TextDecoder('utf-8', { fatal: true });
const UTF8_LENIENT_DECODER = new TextDecoder('utf-8', { fatal: false });

/**
 * Formats bytes into uppercase space-separated two-digit hex pairs.
 */
export function formatBytesAsHex(bytes: Uint8Array): string {
  if (bytes.length === 0) {
    return '';
  }
  const parts: string[] = new Array(bytes.length);
  for (let i = 0; i < bytes.length; i += 1) {
    parts[i] = bytes[i].toString(16).toUpperCase().padStart(2, '0');
  }
  return parts.join(' ');
}

/**
 * Pretty-prints valid JSON objects or arrays; returns null for primitives or invalid JSON.
 */
export function tryFormatJson(text: string): string | null {
  const trimmed = text.trim();
  if (!trimmed.startsWith('{') && !trimmed.startsWith('[')) {
    return null;
  }
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (parsed !== null && typeof parsed === 'object') {
      return JSON.stringify(parsed, null, 2);
    }
    return null;
  } catch {
    return null;
  }
}

function containsControlBytes(bytes: Uint8Array): boolean {
  for (let i = 0; i < bytes.length; i += 1) {
    const b = bytes[i];
    // Flag NUL and non-whitespace C0 control bytes (excluding \t 0x09, \n 0x0A, \r 0x0D)
    if (b < 0x20 && b !== 0x09 && b !== 0x0a && b !== 0x0d) {
      return true;
    }
  }
  return false;
}

function decodeBinaryToBytes(standardBase64: string): Uint8Array {
  const binary = atob(standardBase64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function decodeUtf8Bytes(bytes: Uint8Array): { text: string; hasInvalidUtf8: boolean } {
  try {
    return { text: UTF8_STRICT_DECODER.decode(bytes), hasInvalidUtf8: false };
  } catch {
    return { text: UTF8_LENIENT_DECODER.decode(bytes), hasInvalidUtf8: true };
  }
}

interface NormalizedPayload {
  padded: string;
  isUrlSafe: boolean;
  isDataUri: boolean;
  paddingAdded: boolean;
}

function validateAndNormalizePayload(
  raw: string,
): NormalizedPayload | { status: 'empty' } | { status: 'error'; message: string } {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { status: 'empty' };
  }

  let isDataUri = false;
  let payload = trimmed;
  if (DATA_URI_BASE64_PREFIX.test(payload)) {
    isDataUri = true;
    payload = payload.replace(DATA_URI_BASE64_PREFIX, '');
  }

  const compact = payload.replace(/\s+/g, '');
  if (!compact) {
    return isDataUri
      ? { status: 'error', message: 'Data URI 中的 Base64 数据为空' }
      : { status: 'empty' };
  }

  if (compact.length > MAX_BASE64_INPUT_CHARS) {
    return {
      status: 'error',
      message: '输入内容超过 1 MB 上限，请分段解码',
    };
  }

  if (!VALID_BASE64_PATTERN.test(compact)) {
    return {
      status: 'error',
      message: '包含无效的 Base64 字符（仅允许 A-Z、a-z、0-9、+/ 或 -_ 及末尾 =）',
    };
  }

  const hasStandardChars = /[+/]/.test(compact);
  const hasUrlSafeChars = /[-_]/.test(compact);
  if (hasStandardChars && hasUrlSafeChars) {
    return {
      status: 'error',
      message: '同时混用了标准 Base64 (+/) 与 Base64URL (-_) 字符，请检查输入',
    };
  }

  const firstPadIdx = compact.indexOf('=');
  if (firstPadIdx !== -1) {
    if (!/^={1,2}$/.test(compact.slice(firstPadIdx))) {
      return {
        status: 'error',
        message: '填充符 "=" 位置或数量无效（仅允许末尾出现 1~2 个）',
      };
    }
    if (compact.length % 4 !== 0) {
      return {
        status: 'error',
        message: '带填充符 "=" 的 Base64 长度必须为 4 的倍数',
      };
    }
  } else if (compact.length % 4 === 1) {
    return {
      status: 'error',
      message: 'Base64 长度无效，请检查是否缺少字符',
    };
  }

  const normalized = hasUrlSafeChars
    ? compact.replace(/-/g, '+').replace(/_/g, '/')
    : compact;
  const remainder = normalized.length % 4;
  const paddingAdded = remainder !== 0;

  return {
    padded: paddingAdded ? normalized + '='.repeat(4 - remainder) : normalized,
    isUrlSafe: hasUrlSafeChars,
    isDataUri,
    paddingAdded,
  };
}

/**
 * Decodes standard Base64, Base64URL, unpadded Base64, and Data URI Base64 payloads.
 */
export function decodeBase64(raw: string): Base64DecodeResult {
  const normalized = validateAndNormalizePayload(raw);
  if ('status' in normalized) {
    return normalized;
  }

  try {
    const bytes = decodeBinaryToBytes(normalized.padded);
    const { text, hasInvalidUtf8 } = decodeUtf8Bytes(bytes);
    const hasBinaryBytes = hasInvalidUtf8 || containsControlBytes(bytes);

    return {
      status: 'ok',
      bytes,
      text,
      byteLength: bytes.length,
      isUrlSafe: normalized.isUrlSafe,
      isDataUri: normalized.isDataUri,
      paddingAdded: normalized.paddingAdded,
      hasInvalidUtf8,
      hasBinaryBytes,
    };
  } catch {
    return {
      status: 'error',
      message: '无法解码该 Base64 字符串，请确认格式是否正确',
    };
  }
}
