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

export interface Base64DecodeError {
  status: 'error';
  message: string;
  /** 0-based index in the raw input string where the offending character appears. */
  errorIndex?: number;
  /** The offending character when a specific invalid character caused the error. */
  errorChar?: string;
}

export type Base64DecodeResult =
  | { status: 'empty' }
  | Base64DecodeOk
  | Base64DecodeError;

/** Defensive limit (1 MiB of raw input characters) to keep decoding and rendering responsive. */
export const MAX_BASE64_INPUT_CHARS = 1_048_576;

/** Threshold above which excessive newlines in pasted text are collapsed to prevent textarea layout stalls. */
export const MAX_RAW_NEWLINES_BEFORE_COLLAPSE = 2_000;

/** Max decoded text length for synchronous JSON formatting preview. */
export const MAX_JSON_FORMAT_CHARS = 262_144;

const DATA_URI_BASE64_PREFIX = /^data:[^,\r\n]*;\s*base64,/i;

const UTF8_STRICT_DECODER = new TextDecoder('utf-8', { fatal: true });
const UTF8_LENIENT_DECODER = new TextDecoder('utf-8', { fatal: false });

export interface SanitizeInputOutcome {
  value: string;
  rejectedOversized: boolean;
  collapsedWhitespace: boolean;
  originalLength: number;
}

/**
 * Guards textarea state against oversized pastes (> 1 MiB raw) and pathological newline floods
 * (e.g. hundreds of thousands of `\n` characters) before content enters the DOM.
 */
export function sanitizeBase64Input(raw: string): SanitizeInputOutcome {
  if (raw.length > MAX_BASE64_INPUT_CHARS) {
    return {
      value: '',
      rejectedOversized: true,
      collapsedWhitespace: false,
      originalLength: raw.length,
    };
  }

  let newlineCount = 0;
  for (let i = 0; i < raw.length; i += 1) {
    if (raw.charCodeAt(i) === 0x0a || raw.charCodeAt(i) === 0x0d) {
      newlineCount += 1;
      if (newlineCount > MAX_RAW_NEWLINES_BEFORE_COLLAPSE) {
        break;
      }
    }
  }

  if (newlineCount > MAX_RAW_NEWLINES_BEFORE_COLLAPSE) {
    const trimmedStart = raw.trimStart();
    const prefixMatch = DATA_URI_BASE64_PREFIX.exec(trimmedStart);
    if (prefixMatch) {
      const prefix = prefixMatch[0];
      const rest = trimmedStart.slice(prefix.length).replace(/\s+/g, '');
      return {
        value: prefix + rest,
        rejectedOversized: false,
        collapsedWhitespace: true,
        originalLength: raw.length,
      };
    }
    return {
      value: raw.replace(/\s+/g, ''),
      rejectedOversized: false,
      collapsedWhitespace: true,
      originalLength: raw.length,
    };
  }

  return {
    value: raw,
    rejectedOversized: false,
    collapsedWhitespace: false,
    originalLength: raw.length,
  };
}

/**
 * Formats bytes into uppercase space-separated two-digit hex pairs.
 */
export function formatBytesAsHex(bytes: Uint8Array, maxBytes?: number): string {
  const len = maxBytes !== undefined ? Math.min(bytes.length, maxBytes) : bytes.length;
  if (len === 0) {
    return '';
  }
  const parts: string[] = new Array(len);
  for (let i = 0; i < len; i += 1) {
    parts[i] = bytes[i].toString(16).toUpperCase().padStart(2, '0');
  }
  return parts.join(' ');
}

/**
 * Pretty-prints valid JSON objects or arrays; returns null for primitives, oversized text, or invalid JSON.
 */
export function tryFormatJson(text: string): string | null {
  if (text.length > MAX_JSON_FORMAT_CHARS) {
    return null;
  }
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

function formatOffendingChar(ch: string): string {
  const code = ch.charCodeAt(0);
  if (code < 0x20 || code === 0x7f) {
    return `U+${code.toString(16).toUpperCase().padStart(4, '0')}`;
  }
  return ch;
}

function isWhitespaceCode(code: number): boolean {
  return (
    code === 0x20 ||
    code === 0x09 ||
    code === 0x0a ||
    code === 0x0d ||
    code === 0x0b ||
    code === 0x0c ||
    code === 0xa0 ||
    code === 0xfeff
  );
}

interface NormalizedPayload {
  padded: string;
  isUrlSafe: boolean;
  isDataUri: boolean;
  paddingAdded: boolean;
}

function validateAndNormalizePayload(
  raw: string,
): NormalizedPayload | { status: 'empty' } | Base64DecodeError {
  // O(1) raw-length guard BEFORE any trimming or scanning (prevents freezes on 5MB inputs / newline floods)
  if (raw.length > MAX_BASE64_INPUT_CHARS) {
    return {
      status: 'error',
      message: '输入内容超过 1 MB 上限，请分段解码',
    };
  }

  let startOffset = 0;
  while (startOffset < raw.length && isWhitespaceCode(raw.charCodeAt(startOffset))) {
    startOffset += 1;
  }
  if (startOffset >= raw.length) {
    return { status: 'empty' };
  }

  let isDataUri = false;
  let scanOffset = startOffset;
  const maybePrefix = raw.slice(startOffset, Math.min(raw.length, startOffset + 256));
  const prefixMatch = DATA_URI_BASE64_PREFIX.exec(maybePrefix);
  if (prefixMatch) {
    isDataUri = true;
    scanOffset = startOffset + prefixMatch[0].length;
  }

  // Single-pass scan validating every character while recording exact raw indices for error reporting
  const compactChars: string[] = [];
  let hasStandardChars = false;
  let hasUrlSafeChars = false;
  let firstPadCompactIdx = -1;
  let firstPadRawIdx = -1;
  let padCount = 0;

  for (let i = scanOffset; i < raw.length; i += 1) {
    const code = raw.charCodeAt(i);
    if (isWhitespaceCode(code) || /\s/.test(raw[i])) {
      continue;
    }

    const isAlphaNum =
      (code >= 0x41 && code <= 0x5a) || // A-Z
      (code >= 0x61 && code <= 0x7a) || // a-z
      (code >= 0x30 && code <= 0x39); // 0-9
    const isStd = code === 0x2b || code === 0x2f; // + /
    const isUrl = code === 0x2d || code === 0x5f; // - _
    const isPad = code === 0x3d; // =

    if (!isAlphaNum && !isStd && !isUrl && !isPad) {
      const ch = raw[i];
      return {
        status: 'error',
        message: `第 ${i + 1} 个字符 "${formatOffendingChar(ch)}" 无效（仅允许 A-Z、a-z、0-9、+/ 或 -_ 及末尾 =）`,
        errorIndex: i,
        errorChar: ch,
      };
    }

    if (isStd) {
      if (hasUrlSafeChars) {
        return {
          status: 'error',
          message: `第 ${i + 1} 个字符 "${raw[i]}" 与前面的 Base64URL (-_) 字符冲突，请检查输入`,
          errorIndex: i,
          errorChar: raw[i],
        };
      }
      hasStandardChars = true;
    } else if (isUrl) {
      if (hasStandardChars) {
        return {
          status: 'error',
          message: `第 ${i + 1} 个字符 "${raw[i]}" 与前面的标准 Base64 (+/) 字符冲突，请检查输入`,
          errorIndex: i,
          errorChar: raw[i],
        };
      }
      hasUrlSafeChars = true;
    }

    if (isPad) {
      if (firstPadCompactIdx === -1) {
        firstPadCompactIdx = compactChars.length;
        firstPadRawIdx = i;
      }
      padCount += 1;
      if (padCount > 2) {
        return {
          status: 'error',
          message: `第 ${i + 1} 个字符 "=" 无效：填充符 "=" 仅允许末尾出现 1~2 个`,
          errorIndex: i,
          errorChar: '=',
        };
      }
    } else if (firstPadCompactIdx !== -1) {
      return {
        status: 'error',
        message: `第 ${firstPadRawIdx + 1} 个字符 "=" 位置无效（仅允许出现在末尾）`,
        errorIndex: firstPadRawIdx,
        errorChar: '=',
      };
    }

    compactChars.push(isUrl ? (code === 0x2d ? '+' : '/') : raw[i]);
  }

  if (compactChars.length === 0) {
    return isDataUri
      ? { status: 'error', message: 'Data URI 中的 Base64 数据为空' }
      : { status: 'empty' };
  }

  if (firstPadCompactIdx !== -1) {
    if (compactChars.length % 4 !== 0) {
      return {
        status: 'error',
        message: `第 ${firstPadRawIdx + 1} 个字符 "=" 处填充长度无效：带填充符 "=" 的 Base64 长度必须为 4 的倍数`,
        errorIndex: firstPadRawIdx,
        errorChar: '=',
      };
    }
  } else if (compactChars.length % 4 === 1) {
    return {
      status: 'error',
      message: 'Base64 长度无效（有效字符数除以 4 余 1），请检查是否缺少字符',
    };
  }

  const normalized = compactChars.join('');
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
