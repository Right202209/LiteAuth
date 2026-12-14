import React, { useState } from 'react';
import { formatIpcError } from '../utils/format';
import { LockIcon } from './Icons';

interface LockScreenProps {
  onUnlock: (password: string) => Promise<void>;
}

export const LockScreen: React.FC<LockScreenProps> = ({ onUnlock }) => {
  const [password, setPassword] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!password) {
      setError('请输入主密码');
      return;
    }
    setError(null);
    setSubmitting(true);
    try {
      await onUnlock(password);
      setPassword('');
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <main className="lock-screen">
      <form className="lock-card" onSubmit={handleSubmit}>
        <div className="empty-state-icon" style={{ margin: '0 auto' }}>
          <LockIcon size={30} />
        </div>
        <h1>LiteAuth 已锁定</h1>
        <p>输入主密码以解密本地 2FA 密钥库。</p>

        {error && (
          <div className="error-banner" role="alert">
            {error}
          </div>
        )}

        <div className="field" style={{ textAlign: 'left' }}>
          <label htmlFor="unlock-password">主密码</label>
          <input
            id="unlock-password"
            type="password"
            autoFocus
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            placeholder="请输入主密码"
          />
        </div>

        <button type="submit" className="btn btn-primary" disabled={submitting}>
          {submitting ? '正在解密…' : '解锁'}
        </button>
      </form>
    </main>
  );
};
