import React from 'react';
import ReactDOM from 'react-dom/client';
import './styles/tokens.css';
import './styles/global.css';
import { App } from './App';
import { QuickPopup } from './components/QuickPopup';

const viewMode =
  typeof window !== 'undefined'
    ? new URLSearchParams(window.location.search).get('view')
    : null;

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>{viewMode === 'quick-popup' ? <QuickPopup /> : <App />}</React.StrictMode>,
);
