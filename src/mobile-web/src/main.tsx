import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './app';
import { detectLang, language, WordsLoader } from './i18n/strings';
import { Icon } from './ui/icons';
import './styles/base.css';
import './styles/parts.css';
import './styles/screens.css';

language.set(detectLang());

const root = document.getElementById('root');
if (root) {
  createRoot(root).render(
    <StrictMode>
      <WordsLoader
        // Before the first strings there is nothing to say in words.
        waiting={(failed, retry) => (
          <div className="screen center">
            {failed ? (
              <button type="button" className="icon-btn" aria-label="HoneyPot" onClick={retry}>
                <Icon name="wifi-off" size={28} />
              </button>
            ) : (
              <Icon name="loader-circle" size={28} />
            )}
          </div>
        )}
      >
        <App />
      </WordsLoader>
    </StrictMode>,
  );
}

// Only on a secure origin (Tailscale): over plain Wi-Fi the page works without it.
if (import.meta.env.PROD && 'serviceWorker' in navigator && window.isSecureContext) {
  navigator.serviceWorker.register('/sw.js').catch((error: unknown) => console.warn(error));
}
