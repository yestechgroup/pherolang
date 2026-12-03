/**
 * Registers every Phero Lang surface with Monaco from the generated package
 * (`site/packages/highlighting`, `pherolang grammar`): one Monarch tokenizer
 * and one language configuration per surface, never a hand-written grammar
 * (ADR 0003). Surface ids equal their file extensions.
 */
import type { monaco as Monaco } from './monaco';

type MonacoApi = typeof Monaco;

const tokenizers = import.meta.glob<Record<string, unknown>>(
  '../../../../packages/highlighting/monarch/*.monarch.json',
  { eager: true, import: 'default' },
);
const configurations = import.meta.glob<Record<string, unknown>>(
  '../../../../packages/highlighting/language-configurations/*.json',
  { eager: true, import: 'default' },
);

const idOf = (path: string, suffix: string) => path.slice(path.lastIndexOf('/') + 1, -suffix.length);

/** The language ids registered, one per surface. */
export function registerLanguages(monaco: MonacoApi): string[] {
  const configurationById = new Map(
    Object.entries(configurations).map(([path, value]) => [idOf(path, '.json'), value]),
  );
  const ids: string[] = [];
  for (const [path, tokenizer] of Object.entries(tokenizers)) {
    const id = idOf(path, '.monarch.json');
    monaco.languages.register({ id, extensions: [`.${id}`] });
    monaco.languages.setMonarchTokensProvider(
      id,
      tokenizer as unknown as Monaco.languages.IMonarchLanguage,
    );
    const configuration = configurationById.get(id) as
      | { comments: unknown; brackets: unknown; autoClosingPairs: unknown; surroundingPairs: unknown; wordPattern: string }
      | undefined;
    if (configuration) {
      monaco.languages.setLanguageConfiguration(id, {
        comments: configuration.comments as Monaco.languages.CommentRule,
        brackets: configuration.brackets as Monaco.languages.CharacterPair[],
        autoClosingPairs: configuration.autoClosingPairs as Monaco.languages.IAutoClosingPairConditional[],
        surroundingPairs: configuration.surroundingPairs as Monaco.languages.IAutoClosingPair[],
        wordPattern: new RegExp(configuration.wordPattern, 'g'),
      });
    }
    ids.push(id);
  }
  return ids.sort();
}

/**
 * The editor themes, coloured from the site's measured `--code-*` tokens
 * (the same layer `highlight.css` reads), so the editor and every static code
 * block agree. Token names are the LSP legend the Monarch tokenizers and the
 * server's semantic tokens share.
 */
export function defineThemes(monaco: MonacoApi): { light: string; dark: string } {
  // Resolve any CSS colour the token layer uses (`#fff`, `oklch(…)`, a
  // `color-mix`) to the six-digit hex Monaco's theme accepts.
  const read = (root: HTMLElement, name: string) => {
    const value = getComputedStyle(root).getPropertyValue(name).trim();
    if (value === '') return '';
    const swatch = document.createElement('span');
    swatch.style.color = value;
    root.append(swatch);
    const rgb = getComputedStyle(swatch).color.match(/[\d.]+/g)?.slice(0, 3).map(Number) ?? [];
    swatch.remove();
    if (rgb.length !== 3 || rgb.some(Number.isNaN)) return '';
    return rgb.map((channel) => Math.round(channel).toString(16).padStart(2, '0')).join('');
  };
  const theme = (mode: 'light' | 'dark') => {
    const probe = document.createElement('div');
    probe.dataset.theme = mode;
    probe.hidden = true;
    document.body.append(probe);
    const token = (name: string) => read(probe, `--code-${name}`);
    const rules: Monaco.editor.ITokenThemeRule[] = [
      ['keyword', 'keyword'],
      ['type', 'type'],
      ['function', 'function'],
      ['namespace', 'namespace'],
      ['variable', 'variable'],
      ['parameter', 'parameter'],
      ['property', 'property'],
      ['string', 'string'],
      ['string.escape', 'escape'],
      ['number', 'number'],
      ['comment', 'comment'],
      ['operator', 'operator'],
      ['delimiter', 'punctuation'],
      ['decorator', 'annotation'],
      ['enumMember', 'constant'],
      ['invalid', 'error'],
    ]
      .map(([tokenName, variable]) => ({ token: tokenName!, foreground: token(variable!) }))
      .filter((rule) => rule.foreground !== '');
    rules.push({ token: 'comment.documentation', fontStyle: 'italic' });
    const colors = {
      'editor.background': `#${read(probe, '--code-bg')}`,
      'editor.foreground': `#${token('variable') || read(probe, '--text')}`,
    };
    probe.remove();
    const name = `phero-${mode}`;
    monaco.editor.defineTheme(name, {
      base: mode === 'light' ? 'vs' : 'vs-dark',
      inherit: true,
      rules,
      colors,
      // Let the server's semantic tokens recolour the Monarch first paint.
      ...({ semanticHighlighting: true } as object),
    } as Monaco.editor.IStandaloneThemeData);
    return name;
  };
  return { light: theme('light'), dark: theme('dark') };
}
