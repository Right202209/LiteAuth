import { describe, expect, it } from 'vitest';
import {
  decodeBase64,
  formatBytesAsHex,
  MAX_BASE64_INPUT_CHARS,
  sanitizeBase64Input,
  tryFormatJson,
} from './base64';

describe('decodeBase64', () => {
  it('returns empty status for blank or whitespace-only input', () => {
    expect(decodeBase64('')).toEqual({ status: 'empty' });
    expect(decodeBase64('   \n\t  ')).toEqual({ status: 'empty' });
  });

  it('decodes standard ASCII and multibyte UTF-8 strings', () => {
    const ascii = decodeBase64('SGVsbG8sIFdvcmxkIQ==');
    expect(ascii.status).toBe('ok');
    if (ascii.status === 'ok') {
      expect(ascii.text).toBe('Hello, World!');
      expect(ascii.byteLength).toBe(13);
      expect(formatBytesAsHex(ascii.bytes)).toBe('48 65 6C 6C 6F 2C 20 57 6F 72 6C 64 21');
      expect(ascii.isUrlSafe).toBe(false);
      expect(ascii.isDataUri).toBe(false);
      expect(ascii.paddingAdded).toBe(false);
      expect(ascii.hasInvalidUtf8).toBe(false);
      expect(ascii.hasBinaryBytes).toBe(false);
    }

    // "你好，LiteAuth" in UTF-8 Base64
    const utf8 = decodeBase64('5L2g5aW977yMTGl0ZUF1dGg=');
    expect(utf8.status).toBe('ok');
    if (utf8.status === 'ok') {
      expect(utf8.text).toBe('你好，LiteAuth');
      expect(utf8.hasInvalidUtf8).toBe(false);
      expect(utf8.hasBinaryBytes).toBe(false);
    }
  });

  it('supports Base64URL, missing padding, whitespace, and Data URI prefixes with parameter spaces', () => {
    // Base64URL with '-' and '_' -> bytes [0xFB, 0xEF, 0xFF]
    const urlSafe = decodeBase64('--__');
    expect(urlSafe.status).toBe('ok');
    if (urlSafe.status === 'ok') {
      expect(urlSafe.isUrlSafe).toBe(true);
      expect(formatBytesAsHex(urlSafe.bytes)).toBe('FB EF FF');
      expect(urlSafe.hasInvalidUtf8).toBe(true);
      expect(urlSafe.hasBinaryBytes).toBe(true);
    }

    // Missing padding + embedded newlines: "Hello" -> "SGVsbG8"
    const unpadded = decodeBase64('SGVs\n bG8');
    expect(unpadded.status).toBe('ok');
    if (unpadded.status === 'ok') {
      expect(unpadded.text).toBe('Hello');
      expect(unpadded.paddingAdded).toBe(true);
    }

    // Data URI prefix including spaces around parameters
    const dataUri = decodeBase64('data:text/plain; charset=utf-8; base64,SGVsbG8=');
    expect(dataUri.status).toBe('ok');
    if (dataUri.status === 'ok') {
      expect(dataUri.text).toBe('Hello');
      expect(dataUri.isDataUri).toBe(true);
    }
  });

  it('flags NUL and C0 control bytes as binary payloads while allowing whitespace controls', () => {
    // AAAA -> [0x00, 0x00, 0x00]
    const nulBytes = decodeBase64('AAAA');
    expect(nulBytes.status).toBe('ok');
    if (nulBytes.status === 'ok') {
      expect(nulBytes.hasInvalidUtf8).toBe(false);
      expect(nulBytes.hasBinaryBytes).toBe(true);
      expect(formatBytesAsHex(nulBytes.bytes)).toBe('00 00 00');
    }

    // "a\tb\nc\r" -> valid text, not binary
    const whitespaceText = decodeBase64(btoa('a\tb\nc\r'));
    expect(whitespaceText.status).toBe('ok');
    if (whitespaceText.status === 'ok') {
      expect(whitespaceText.hasBinaryBytes).toBe(false);
    }
  });

  it('rejects oversized inputs beyond MAX_BASE64_INPUT_CHARS including newline floods', () => {
    const oversized = 'A'.repeat(MAX_BASE64_INPUT_CHARS + 4);
    const res = decodeBase64(oversized);
    expect(res.status).toBe('error');
    if (res.status === 'error') {
      expect(res.message).toContain('1 MB');
    }

    const newlineFlood = `QQ${'\n'.repeat(MAX_BASE64_INPUT_CHARS + 10)}QQ`;
    expect(decodeBase64(newlineFlood).status).toBe('error');
    expect(sanitizeBase64Input(newlineFlood).rejectedOversized).toBe(true);

    // Excessive newlines within 1MB are collapsed so textarea never stalls
    const mediumNewlines = `QQ${'\n'.repeat(5_000)}QQ`;
    const sanitized = sanitizeBase64Input(mediumNewlines);
    expect(sanitized.rejectedOversized).toBe(false);
    expect(sanitized.collapsedWhitespace).toBe(true);
    expect(sanitized.value).toBe('QQQQ');
  });

  it('pinpoints the exact offending character and 1-based position in long inputs', () => {
    const input = `${'A'.repeat(100)}!${'A'.repeat(99)}`;
    const res = decodeBase64(input);
    expect(res.status).toBe('error');
    if (res.status === 'error') {
      expect(res.message).toContain('第 101 个字符');
      expect(res.message).toContain('!');
      expect(res.errorIndex).toBe(100);
      expect(res.errorChar).toBe('!');
    }
  });

  it('rejects malformed Base64 strings with clear error messages', () => {
    expect(decodeBase64('SGVs@bG8=').status).toBe('error');
    expect(decodeBase64('abcde').status).toBe('error');
    expect(decodeBase64('SG=VsbG8=').status).toBe('error');
    expect(decodeBase64('SG===').status).toBe('error');
    expect(decodeBase64('SGVs=').status).toBe('error');
    expect(decodeBase64('ab+c-d==').status).toBe('error');
    expect(decodeBase64('data:text/plain;base64,   ').status).toBe('error');
  });
});

describe('formatBytesAsHex & tryFormatJson', () => {
  it('formats byte arrays into spaced uppercase hex and supports maxBytes prefixing', () => {
    expect(formatBytesAsHex(new Uint8Array([0x00, 0x0a, 0xff]))).toBe('00 0A FF');
    expect(formatBytesAsHex(new Uint8Array([0x00, 0x0a, 0xff]), 2)).toBe('00 0A');
    expect(formatBytesAsHex(new Uint8Array([]))).toBe('');
  });

  it('only formats JSON objects and arrays', () => {
    expect(tryFormatJson('[1,2]')).toBe('[\n  1,\n  2\n]');
    expect(tryFormatJson('{"a":1}')).toBe('{\n  "a": 1\n}');
    expect(tryFormatJson('123')).toBeNull();
    expect(tryFormatJson('"hello"')).toBeNull();
    expect(tryFormatJson('{broken')).toBeNull();
  });
});
