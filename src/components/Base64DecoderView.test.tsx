import { describe, expect, it, vi, afterEach } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Base64DecoderView } from './Base64DecoderView';

function mockClipboard(readValue = 'SGVsbG8=') {
  const writeText = vi.fn<(_text: string) => Promise<void>>().mockResolvedValue(undefined);
  const readText = vi.fn<() => Promise<string>>().mockResolvedValue(readValue);
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText, readText },
  });
  return { writeText, readText };
}

describe('Base64DecoderView', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('shows empty state initially and decodes live with keyboard-accessible output tabs', async () => {
    const user = userEvent.setup();
    const { writeText } = mockClipboard();
    const onNotify = vi.fn();
    render(<Base64DecoderView onNotify={onNotify} />);

    expect(screen.getByText(/粘贴或输入 Base64 字符串/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '清空' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '复制结果' })).toBeDisabled();
    expect(screen.getByRole('tabpanel')).toBeInTheDocument();

    const input = screen.getByLabelText('Base64 输入');
    await user.type(input, '5L2g5aW9');

    expect(screen.getByTestId('base64-output')).toHaveTextContent('你好');
    expect(screen.getByText('6 字节')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制结果' })).toBeEnabled();

    // Switch to Hex mode via ArrowRight on the active tab
    const utf8Tab = screen.getByRole('tab', { name: 'UTF-8 文本' });
    utf8Tab.focus();
    await user.keyboard('{ArrowRight}');
    const hexTab = screen.getByRole('tab', { name: 'Hex 十六进制' });
    expect(hexTab).toHaveFocus();
    expect(hexTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByTestId('base64-output')).toHaveTextContent('E4 BD A0 E5 A5 BD');

    // Copy active output without leaking decoded text into toast
    await user.click(screen.getByRole('button', { name: '复制结果' }));
    expect(writeText).toHaveBeenCalledWith('E4 BD A0 E5 A5 BD');
    expect(onNotify).toHaveBeenCalledWith('已复制解码结果');
  });

  it('supports JSON pretty-printing toggle, paste, and clear', async () => {
    const user = userEvent.setup();
    // {"a":1} -> eyJhIjoxfQ
    mockClipboard('eyJhIjoxfQ');
    const onNotify = vi.fn();
    render(<Base64DecoderView onNotify={onNotify} />);

    await user.click(screen.getByRole('button', { name: '粘贴' }));
    expect(await screen.findByTestId('base64-output')).toHaveTextContent('{"a":1}');
    expect(onNotify).toHaveBeenCalledWith('已粘贴剪贴板内容');

    const jsonToggle = screen.getByRole('button', { name: 'JSON 美化' });
    expect(jsonToggle).toHaveAttribute('aria-pressed', 'false');
    await user.click(jsonToggle);
    expect(jsonToggle).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('base64-output').textContent).toBe('{\n  "a": 1\n}');

    await user.click(screen.getByRole('button', { name: '清空' }));
    expect(screen.getByLabelText('Base64 输入')).toHaveValue('');
    expect(screen.queryByTestId('base64-output')).not.toBeInTheDocument();
  });

  it('handles clipboard errors and empty clipboard gracefully', async () => {
    const user = userEvent.setup();
    const { readText, writeText } = mockClipboard('');
    const onNotify = vi.fn();
    render(<Base64DecoderView onNotify={onNotify} />);

    await user.click(screen.getByRole('button', { name: '粘贴' }));
    expect(onNotify).toHaveBeenCalledWith('剪贴板为空');

    readText.mockRejectedValueOnce(new Error('denied'));
    await user.click(screen.getByRole('button', { name: '粘贴' }));
    expect(onNotify).toHaveBeenCalledWith('读取剪贴板失败，请直接按 Ctrl+V 粘贴');

    await user.type(screen.getByLabelText('Base64 输入'), 'SGVsbG8=');
    writeText.mockRejectedValueOnce(new Error('denied'));
    await user.click(screen.getByRole('button', { name: '复制结果' }));
    expect(onNotify).toHaveBeenCalledWith('复制失败，请手动选择结果文本');
  });

  it('displays error banner for invalid Base64 and binary hint for non-text or NUL bytes', async () => {
    const user = userEvent.setup();
    render(<Base64DecoderView onNotify={vi.fn()} />);

    const input = screen.getByLabelText('Base64 输入');
    await user.type(input, 'invalid@@@');
    expect(screen.getByRole('alert')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制结果' })).toBeDisabled();

    await user.clear(input);
    await user.type(input, '--__');
    expect(screen.getByText('URL-Safe')).toBeInTheDocument();
    expect(screen.getByText(/包含非文本二进制字节/)).toBeInTheDocument();

    // NUL bytes (AAAA -> 00 00 00) should also show binary hint
    await user.clear(input);
    await user.type(input, 'AAAA');
    expect(screen.getByText(/包含非文本二进制字节/)).toBeInTheDocument();
  });
});
