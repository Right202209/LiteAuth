import React from 'react';

interface SnackBarProps {
  message: string | null;
}

export const SnackBar: React.FC<SnackBarProps> = ({ message }) => {
  if (!message) {
    return null;
  }
  return (
    <div className="snackbar" role="status" aria-live="polite">
      <span>{message}</span>
    </div>
  );
};
