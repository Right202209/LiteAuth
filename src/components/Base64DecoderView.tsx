import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  decodeBase64,
  formatBytesAsHex,
  MAX_BASE64_INPUT_CHARS,
  sanitizeBase64Input,
  tryFormatJson,
} from '../utils/base64';
import { CopyIcon } from './Icons';

export type Base64OutputFormat = 'utf8' | 'hex';

export interface Base64SessionState {
  rawInput: string;
  outputFormat: Base64OutputFormat;
  prettyJson: boolean;
}

export const INITIAL_BASE64_SESSION_STATE: Base64SessionState = {
  rawInput: '',
  outputFormat: 'utf8',
  prettyJson: false,
};

const OUTPUT_TABS: ReadonlyArray<{ key: Base64OutputFormat; label: string }> = [
  { key: 'utf8', label: 'UTF-8 文本' },
  { key: 'hex', label: 'Hex 十六进制' },
];

const DEBOUNCE_THRESHOLD_CHARS = 16_384;
const DEBOUNCE_DELAY_MS = 150;
const INITIAL_UTF8_PREVIEW_CHARS = 32_768;
const INITIAL_HEX_PREVIEW_BYTES = 8_192;
const INPUT_WARNING_RATIO = 0.8;

interface Base64DecoderViewProps {
  onNotify: (message: string) => void;
  sessionState?: Base64SessionState;
  onSessionStateChange?: React.Dispatch<React.SetStateAction<Base64SessionState>>;
  onCopyText?: (text: string) => Promise<void>;
  onReadClipboardText?: () => Promise<string | null>;
}

function formatCharSize(chars: number): string {
  if (chars >= 1_048_576) {
    return `${(chars / 1_048_576).toFixed(2)} MB`;
  }
  if (chars >= 1_024) {
    return `${(chars / 1_024).toFixed(1)} KB`;
  }
  return `${chars} 字符`;
}

export const Base64DecoderView: React.FC<Base64DecoderViewProps> = ({
  onNotify,
  sessionState,
  onSessionStateChange,
  onCopyText,
  onReadClipboardText,
}) => {
  const [localState, setLocalState] = useState<Base64SessionState>(INITIAL_BASE64_SESSION_STATE);
  const state = sessionState ?? localState;
  const setState = onSessionStateChange ?? setLocalState;
  const { rawInput, outputFormat, prettyJson } = state;

  const [debouncedInput, setDebouncedInput] = useState(rawInput);
  const [pasteError, setPasteError] = useState<string | null>(null);
  const [utf8PreviewLimit, setUtf8PreviewLimit] = useState(INITIAL_UTF8_PREVIEW_CHARS);
  const [hexPreviewBytes, setHexPreviewBytes] = useState(INITIAL_HEX_PREVIEW_BYTES);

  const mountedRef = useRef(true);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const tabRefs = useRef<Record<Base64OutputFormat, HTMLButtonElement | null>>({
    utf8: null,
    hex: null,
  });

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  // Instant decode for small inputs; debounced for large inputs (>16 KB) so typing never stalls.
  useEffect(() => {
    if (rawInput.length <= DEBOUNCE_THRESHOLD_CHARS) {
      setDebouncedInput(rawInput);
      return;
    }
    const timer = window.setTimeout(() => {
      setDebouncedInput(rawInput);
    }, DEBOUNCE_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [rawInput]);

  // Reset preview slice when input or output tab changes
  useEffect(() => {
    setUtf8PreviewLimit(INITIAL_UTF8_PREVIEW_CHARS);
    setHexPreviewBytes(INITIAL_HEX_PREVIEW_BYTES);
  }, [debouncedInput, outputFormat]);

  const decodingPending = rawInput !== debouncedInput;
  const result = useMemo(() => decodeBase64(debouncedInput), [debouncedInput]);

  // Compute formatted JSON lazily only when UTF-8 tab is active and decoded text has no binary bytes
  const formattedJson = useMemo(() => {
    if (result.status !== 'ok' || outputFormat !== 'utf8' || result.hasBinaryBytes) {
      return null;
    }
    return tryFormatJson(result.text);
  }, [result, outputFormat]);

  // Compute ONLY the preview slice for rendering so 1MB inputs switch UTF-8 <-> Hex in <5ms
  const preview = useMemo(() => {
    if (result.status !== 'ok') {
      return { text: '', truncated: false, shownLabel: '', totalLabel: '' };
    }
    if (outputFormat === 'hex') {
      const shownBytes = Math.min(result.bytes.length, hexPreviewBytes);
      const truncated = result.bytes.length > shownBytes;
      return {
        text: formatBytesAsHex(result.bytes, shownBytes),
        truncated,
        shownLabel: `${shownBytes.toLocaleString()} 字节`,
        totalLabel: `${result.bytes.length.toLocaleString()} 字节`,
      };
    }
    const fullText = prettyJson && formattedJson !== null ? formattedJson : result.text;
    const truncated = fullText.length > utf8PreviewLimit;
    return {
      text: truncated ? fullText.slice(0, utf8PreviewLimit) : fullText,
      truncated,
      shownLabel: `${Math.min(fullText.length, utf8PreviewLimit).toLocaleString()} 字符`,
      totalLabel: `${fullText.length.toLocaleString()} 字符`,
    };
  }, [result, outputFormat, prettyJson, formattedJson, utf8PreviewLimit, hexPreviewBytes]);

  const applyInputValue = (candidate: string) => {
    const sanitized = sanitizeBase64Input(candidate);
    if (sanitized.rejectedOversized) {
      const msg = `输入内容超过 1 MB 上限（当前 ${formatCharSize(sanitized.originalLength)}），请分段解码`;
      setPasteError(msg);
      onNotify(msg);
      return false;
    }
    setPasteError(null);
    setState((prev) => ({ ...prev, rawInput: sanitized.value }));
    if (sanitized.collapsedWhitespace) {
      onNotify('检测到大量换行/空白，已自动折叠空白字符');
    }
    return true;
  };

  const handleTextareaChange = (e: React.ChangeEvent<HTMLTextAreaElement>) => {
    applyInputValue(e.target.value);
  };

  const handleTextareaPaste = (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const pasted = e.clipboardData?.getData('text');
    if (typeof pasted !== 'string') {
      return;
    }
    const el = e.currentTarget;
    const start = el.selectionStart ?? rawInput.length;
    const end = el.selectionEnd ?? rawInput.length;
    const nextValue = rawInput.slice(0, start) + pasted + rawInput.slice(end);
    const sanitized = sanitizeBase64Input(nextValue);

    if (sanitized.rejectedOversized || sanitized.collapsedWhitespace) {
      e.preventDefault();
      if (sanitized.rejectedOversized) {
        const msg = `粘贴内容超过 1 MB 上限（合计 ${formatCharSize(sanitized.originalLength)}），已阻止粘贴，请分段解码`;
        setPasteError(msg);
        onNotify(msg);
      } else {
        setPasteError(null);
        setState((prev) => ({ ...prev, rawInput: sanitized.value }));
        onNotify('检测到大量换行/空白，已自动折叠空白字符');
      }
    }
  };

  const readClipboard = async (): Promise<string | null> => {
    if (onReadClipboardText) {
      return onReadClipboardText();
    }
    if (!navigator.clipboard?.readText) {
      throw new Error('UNSUPPORTED');
    }
    return navigator.clipboard.readText();
  };

  const writeClipboard = async (text: string): Promise<void> => {
    if (onCopyText) {
      await onCopyText(text);
      return;
    }
    if (!navigator.clipboard?.writeText) {
      throw new Error('UNSUPPORTED');
    }
    await navigator.clipboard.writeText(text);
  };

  const handlePaste = async () => {
    try {
      const text = await readClipboard();
      if (!mountedRef.current) {
        return;
      }
      if (!text) {
        onNotify('剪贴板为空');
        return;
      }
      if (applyInputValue(text)) {
        onNotify('已粘贴剪贴板内容');
      }
    } catch (err) {
      if (!mountedRef.current) {
        return;
      }
      if (err instanceof Error && err.message === 'UNSUPPORTED') {
        onNotify('当前环境不支持读取剪贴板，请直接按 Ctrl+V 粘贴');
      } else {
        onNotify('读取剪贴板失败，请直接按 Ctrl+V 粘贴');
      }
    }
  };

  const handleClear = () => {
    setPasteError(null);
    setState((prev) => ({ ...prev, rawInput: '', prettyJson: false }));
  };

  const handleCopyOutput = async () => {
    if (result.status !== 'ok') {
      return;
    }
    try {
      // Compute full output on demand so copying always includes every byte/char even when preview is truncated
      const fullOutput =
        outputFormat === 'hex'
          ? formatBytesAsHex(result.bytes)
          : prettyJson && formattedJson !== null
            ? formattedJson
            : result.text;
      await writeClipboard(fullOutput);
      if (mountedRef.current) {
        onNotify('已复制解码结果');
      }
    } catch (err) {
      if (!mountedRef.current) {
        return;
      }
      if (err instanceof Error && err.message === 'UNSUPPORTED') {
        onNotify('当前环境不支持复制，请手动选择结果文本');
      } else {
        onNotify('复制失败，请手动选择结果文本');
      }
    }
  };

  const handleLocateError = (errorIndex: number) => {
    const el = textareaRef.current;
    if (!el) {
      return;
    }
    el.focus();
    const clamped = Math.max(0, Math.min(errorIndex, rawInput.length));
    el.setSelectionRange(clamped, Math.min(clamped + 1, rawInput.length));
  };

  const handleTabKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>, idx: number) => {
    let nextIdx: number | null = null;
    if (e.key === 'ArrowRight') {
      nextIdx = (idx + 1) % OUTPUT_TABS.length;
    } else if (e.key === 'ArrowLeft') {
      nextIdx = (idx - 1 + OUTPUT_TABS.length) % OUTPUT_TABS.length;
    } else if (e.key === 'Home') {
      nextIdx = 0;
    } else if (e.key === 'End') {
      nextIdx = OUTPUT_TABS.length - 1;
    }
    if (nextIdx !== null) {
      e.preventDefault();
      const nextTab = OUTPUT_TABS[nextIdx].key;
      setState((prev) => ({ ...prev, outputFormat: nextTab }));
      tabRefs.current[nextTab]?.focus();
    }
  };

  const charRatio = rawInput.length / MAX_BASE64_INPUT_CHARS;
  const nearLimit = charRatio >= INPUT_WARNING_RATIO;

  return (
    <main className="base64-view" aria-label="Base64 解码工具">
      <section className="base64-card base64-input-card">
        <div className="base64-card-header">
          <div className="base64-card-title-group">
            <label htmlFor="base64-input" className="base64-section-label">
              Base64 输入
            </label>
            {result.status === 'ok' && result.isUrlSafe && (
              <span className="base64-badge">URL-Safe</span>
            )}
            {result.status === 'ok' && result.isDataUri && (
              <span className="base64-badge">Data URI</span>
            )}
            {result.status === 'ok' && result.paddingAdded && (
              <span className="base64-badge">已补齐 =</span>
            )}
          </div>
          <div className="base64-header-actions">
            <button
              type="button"
              className="base64-chip-btn"
              onClick={() => void handlePaste()}
            >
              粘贴
            </button>
            <button
              type="button"
              className="base64-chip-btn"
              disabled={rawInput.length === 0}
              onClick={handleClear}
            >
              清空
            </button>
          </div>
        </div>

        <textarea
          ref={textareaRef}
          id="base64-input"
          className="base64-textarea"
          maxLength={MAX_BASE64_INPUT_CHARS}
          value={rawInput}
          onChange={handleTextareaChange}
          onPaste={handleTextareaPaste}
          placeholder="粘贴或输入 Base64 / Base64URL 字符串…"
          spellCheck={false}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="off"
        />

        <div className="base64-input-footer">
          <span
            className={`base64-char-count${nearLimit ? ' near-limit' : ''}`}
            data-testid="base64-char-count"
          >
            {rawInput.length.toLocaleString()} / {MAX_BASE64_INPUT_CHARS.toLocaleString()} 字符（上限 1 MB）
          </span>
          {decodingPending && <span className="base64-meta-pill">解码中…</span>}
        </div>
      </section>

      <div className="base64-toolbar">
        <div className="tab-strip base64-mode-tabs" role="tablist" aria-label="输出格式">
          {OUTPUT_TABS.map(({ key, label }, idx) => (
            <button
              key={key}
              ref={(el) => {
                tabRefs.current[key] = el;
              }}
              id={`base64-tab-${key}`}
              type="button"
              role="tab"
              aria-selected={outputFormat === key}
              aria-controls="base64-output-panel"
              tabIndex={outputFormat === key ? 0 : -1}
              className={`tab-btn${outputFormat === key ? ' active' : ''}`}
              onClick={() => setState((prev) => ({ ...prev, outputFormat: key }))}
              onKeyDown={(e) => handleTabKeyDown(e, idx)}
            >
              {label}
            </button>
          ))}
        </div>

        {formattedJson !== null && (
          <button
            type="button"
            className={`base64-toggle-btn${prettyJson ? ' active' : ''}`}
            aria-pressed={prettyJson}
            onClick={() => setState((prev) => ({ ...prev, prettyJson: !prev.prettyJson }))}
          >
            JSON 美化
          </button>
        )}
      </div>

      <section
        id="base64-output-panel"
        role="tabpanel"
        aria-labelledby={`base64-tab-${outputFormat}`}
        className="base64-card base64-output-card"
      >
        <div className="base64-card-header">
          <div className="base64-card-title-group">
            <span className="base64-section-label">解码结果</span>
            {result.status === 'ok' && (
              <span className="base64-meta-pill">{result.byteLength.toLocaleString()} 字节</span>
            )}
          </div>
          <button
            type="button"
            className="base64-copy-btn"
            disabled={result.status !== 'ok'}
            onClick={() => void handleCopyOutput()}
          >
            <CopyIcon size={14} />
            <span>复制结果</span>
          </button>
        </div>

        <div className="base64-output-body">
          {pasteError && (
            <div className="error-banner" role="alert">
              {pasteError}
            </div>
          )}

          {result.status === 'error' && (
            <div className="error-banner base64-error-row" role="alert">
              <span>{result.message}</span>
              {result.errorIndex !== undefined && (
                <button
                  type="button"
                  className="base64-chip-btn"
                  onClick={() => handleLocateError(result.errorIndex!)}
                >
                  定位错误字符
                </button>
              )}
            </div>
          )}

          {result.status === 'empty' && !pasteError && (
            <div className="base64-empty-hint">
              <p>粘贴或输入 Base64 字符串，实时显示解码结果</p>
              <span>支持标准 Base64、Base64URL、Data URI 及自动补齐 &ldquo;=&rdquo;</span>
            </div>
          )}

          {result.status === 'ok' && (
            <>
              {outputFormat === 'utf8' && result.hasBinaryBytes && (
                <div className="info-box base64-binary-hint">
                  包含非文本二进制字节，建议切换为「Hex 十六进制」查看完整内容
                </div>
              )}
              {preview.truncated && (
                <div className="info-box base64-preview-notice" data-testid="base64-preview-notice">
                  <span>
                    结果较大，当前预览前 {preview.shownLabel}（共 {preview.totalLabel}；点击「复制结果」将复制全部内容）
                  </span>
                  <button
                    type="button"
                    className="base64-chip-btn"
                    onClick={() => {
                      if (outputFormat === 'hex') {
                        setHexPreviewBytes((prev) => prev + INITIAL_HEX_PREVIEW_BYTES);
                      } else {
                        setUtf8PreviewLimit((prev) => prev + INITIAL_UTF8_PREVIEW_CHARS);
                      }
                    }}
                  >
                    加载更多
                  </button>
                </div>
              )}
              <pre
                className={`base64-output-content${outputFormat === 'hex' ? ' hex' : ''}`}
                data-testid="base64-output"
              >
                {preview.text}
              </pre>
            </>
          )}
        </div>
      </section>
    </main>
  );
};
