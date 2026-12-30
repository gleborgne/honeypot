// The model of a conversation and its effort: what its harness offers now.

import { api } from '../api/client';
import type { EngineBody } from '../api/types/EngineBody';
import type { EngineChoice } from '../api/types/EngineChoice';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { talkPath, type Talk } from '../state/talk';
import { MenuSheet, type MenuLine } from '../ui/menu';
import { useDoing } from './doing';
import { failure } from './failure';

export function EngineSheet({ talk, about, only = null, onClose }: {
  talk: Talk;
  /** Whose model it is. */
  about: string;
  /** Else both, one after the other. */
  only?: 'model' | 'effort' | null;
  onClose: () => void;
}) {
  const words = useWords();
  const { t } = words;
  const { run, disabled } = useDoing();
  const engine = useResource(`engine:${talkPath(talk)}`, () => api.engine(talk), false);
  const { data } = engine;
  const lines = (choices: EngineChoice[], body: (id: string) => EngineBody, said: string, icon: MenuLine['icon']): MenuLine[] =>
    choices.map((choice) => ({
      icon,
      label: choice.name,
      chosen: choice.on,
      disabled,
      act: () => {
        onClose();
        if (!choice.on) void run(() => api.setEngine(talk, body(choice.id)), t(said, { name: choice.name }));
      },
    }));
  const models = data && only !== 'effort' ? lines(data.models, (model) => ({ model, effort: null }), 'engine.model_set', 'bot') : [];
  const efforts = data && only !== 'model' ? lines(data.efforts, (effort) => ({ model: null, effort }), 'engine.effort_set', 'gauge') : [];
  const nothing = !data
    ? engine.error
      ? failure(words, engine.error)
      : t('engine.loading')
    : models.length + efforts.length === 0
      ? t('engine.none')
      : null;
  return (
    <MenuSheet
      title={t(only === 'effort' ? 'engine.effort' : 'engine.model')}
      detail={about}
      groups={[models, efforts]}
      note={[only === 'effort' ? null : data?.note, nothing ? null : t('engine.next')].filter(Boolean).join(' ')}
      onClose={onClose}
    >
      {nothing ? <p role="status">{nothing}</p> : null}
    </MenuSheet>
  );
}
