import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './app';
import { BOOTSTRAP } from './i18n/bootstrap';
import { detectLang, language, WordsLoader } from './i18n/strings';
import { clearNotices } from './state/push';
import { Icon } from './ui/icons';
import './styles/base.css';
import './styles/parts.css';
import './styles/screens.css';
import './styles/glance.css';
import './styles/delivery.css';
import './styles/task.css';
import './styles/thread.css';
import './styles/logbook.css';
import './styles/document.css';
import './styles/points.css';
import './styles/to-try.css';
import './styles/review.css';
import './styles/team.css';
import './styles/menu.css';
import './styles/project.css';
import './styles/motion.css';
import './state/theme';

language.set(detectLang());
// iOS draws `:active` only on a page that listens to touches.
document.addEventListener('touchstart', () => {}, { passive: true });

const root = document.getElementById('root');
if (root) {
  createRoot(root).render(
    <StrictMode>
      <WordsLoader
        waiting={(failed, retry) => (
          <div className="screen center">
            {failed ? (
              <div className="empty" role="alert">
                <Icon name="wifi-off" size={28} />
                <p className="empty-title">{BOOTSTRAP[detectLang()].offline}</p>
                <button type="button" className="btn btn-secondary" onClick={retry}>
                  {BOOTSTRAP[detectLang()].retry}
                </button>
              </div>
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
  const clear = () => void clearNotices().catch(() => {});
  clear();
  document.addEventListener('visibilitychange', clear);
}
