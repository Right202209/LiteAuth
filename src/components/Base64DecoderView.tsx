import React, { useEffect, useMemo, useRef, useState } from 'react';
import { decodeBase64, formatBytesAsHex, tryFormatJson } from '../utils/base64';
import { CopyIcon } from './Icons';

type OutputFormat = 'utf8' | 'hex';

const OUTPUT_TABS: ReadonlyArray<{ key: OutputFormat; label: string }> = [
  { key: 'utf8', label: 'UTF-8 文本' },
  { key: 'hex', label: 'Hex 十六进制' },
];

interface Base64DecoderViewProps {
  onNotify: (message: string) => void;
}

export const Base64DecoderView: React.FC<Base64DecoderViewProps> = ({ onNotify }) => {
  const [rawInput, setRawInput] = useState('');
  const [outputFormat, setOutputFormat] = useState<OutputFormat>('utf8');
  const [prettyJson, setPrettyJson] = useState(false);
  const mountedRef = useRef(true);
  const tabRefs = useRef<Record<OutputFormat, HTMLButtonElement | null>>({
    utf8: null,
    hex: null,
  });

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const result = useMemo(() => decodeBase64(rawInput), [rawInput]);

  // Compute formatted JSON lazily only when UTF-8 tab is active and decoded text has no binary bytes
  const formattedJson = useMemo(() => {
    if (result.status !== 'ok' || outputFormat !== 'utf8' || result.hasBinaryBytes) {
      return null;
    }
    return tryFormatJson(result.text);
  }, [result, outputFormat]);

  // Compute hex string lazily only when Hex tab is active
  const displayedOutput = useMemo(() => {
    if (result.status !== 'ok') {
      return '';
    }
    if (outputFormat === 'hex') {
      return formatBytesAsHex(result.bytes);
    }
    if (prettyJson && formattedJson !== null) {
      return formattedJson;
    }
    return result.text;
  }, [result, outputFormat, prettyJson, formattedJson]);

  const handlePaste = async () => {
    if (!navigator.clipboard?.readText) {
      onNotify('当前环境不支持读取剪贴板，请直接按 Ctrl+V 粘贴');
      return;
    }
    try {
      const text = await navigator.clipboard.readText();
      if (!mountedRef.current) {
        return;
      }
      if (!text) {
        onNotify('剪贴板为空');
        return;
      }
      setRawInput(text);
      onNotify('已粘贴剪贴板内容');
    } catch {
      if (mountedRef.current) {
        onNotify('读取剪贴板失败，请直接按 Ctrl+V 粘贴');
      }
    }
  };

  const handleClear = () => {
    setRawInput('');
    setPrettyJson(false);
  };

  const handleCopyOutput = async () => {
    if (result.status !== 'ok') {
      return;
    }
    if (!navigator.clipboard?.writeText) {
      onNotify('当前环境不支持复制，请手动选择结果文本');
      return;
    }
    try {
      await navigator.clipboard.writeText(displayedOutput);
      if (mountedRef.current) {
        onNotify('已复制解码结果');
      }
    } catch {
      if (mountedRef.current) {
        onNotify('复制失败，请手动选择结果文本');
      }
    }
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
      setOutputFormat(nextTab);
      tabRefs.current[nextTab]?.focus();
    }
  };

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
          id="base64-input"
          className="base64-textarea"
          value={rawInput}
          onChange={(e) => setRawInput(e.target.value)}
          placeholder="粘贴或输入 Base64 / Base64URL 字符串…"
          spellCheck={false}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="off"
        />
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
              onClick={() => setOutputFormat(key)}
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
            onClick={() => setPrettyJson((prev) => !prev)}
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
              <span className="base64-meta-pill">{result.byteLength} 字节</span>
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
          {result.status === 'error' && (
            <div className="error-banner" role="alert">
              {result.message}
            </div>
          )}

          {result.status === 'empty' && (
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
              <pre
                className={`base64-output-content${outputFormat === 'hex' ? ' hex' : ''}`}
                data-testid="base64-output"
              >
                {displayedOutput}
              </pre>
            </>
          )}
        </div>
      </section>
    </main>
  );
};
