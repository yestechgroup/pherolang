// Copies the compiler-generated grammars and language configurations of
// every Phero Lang surface into the extension, and writes the manifest's
// language contributions from the one surface table (RN15, ADR 0003).
//
// Sources, all generated and checked elsewhere:
//   * site/packages/highlighting/{grammars,language-configurations} —
//     `pherolang grammar --out site/packages/highlighting`, guarded by
//     `pherolang grammar --check`;
//   * site/data/surfaces.json — the surface ids, extensions and names,
//     written by site/scripts/sync-model.mjs.
//
// The copies are gitignored; package.json is committed, so
// `node sync-grammar.mjs --check` fails when its contributions drift from
// the surface table (the site test suite runs it).
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const pkg = join(root, 'site', 'packages', 'highlighting');
const check = process.argv.includes('--check');

const { surfaces } = JSON.parse(readFileSync(join(root, 'site', 'data', 'surfaces.json'), 'utf8'));

/** The manifest's `contributes.languages` / `grammars` for the surfaces. */
export function contributions(list) {
  return {
    languages: list.map((surface) => ({
      id: surface.id,
      aliases: [surface.name, surface.id],
      extensions: [surface.extension],
      configuration: `./language-configurations/${surface.id}.json`,
    })),
    grammars: list.map((surface) => ({
      language: surface.id,
      scopeName: `source.${surface.id}`,
      path: `./syntaxes/${surface.id}.tmLanguage.json`,
    })),
    activationEvents: list.map((surface) => `onLanguage:${surface.id}`),
  };
}

const manifestPath = join(here, 'package.json');
const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
const wanted = contributions(surfaces);
manifest.activationEvents = wanted.activationEvents;
manifest.contributes.languages = wanted.languages;
manifest.contributes.grammars = wanted.grammars;
const text = `${JSON.stringify(manifest, null, 2)}\n`;

if (check) {
  if (readFileSync(manifestPath, 'utf8') !== text) {
    console.error(
      'editors/vscode/package.json drifted from site/data/surfaces.json; run `node editors/vscode/sync-grammar.mjs`',
    );
    process.exit(1);
  }
  console.log(`editors/vscode/package.json lists the ${surfaces.length} surfaces`);
} else {
  writeFileSync(manifestPath, text);
  mkdirSync(join(here, 'syntaxes'), { recursive: true });
  mkdirSync(join(here, 'language-configurations'), { recursive: true });
  for (const surface of surfaces) {
    copyFileSync(
      join(pkg, 'grammars', `${surface.id}.tmLanguage.json`),
      join(here, 'syntaxes', `${surface.id}.tmLanguage.json`),
    );
    copyFileSync(
      join(pkg, 'language-configurations', `${surface.id}.json`),
      join(here, 'language-configurations', `${surface.id}.json`),
    );
  }
  console.log(`copied the generated grammars of ${surfaces.length} surfaces`);
}
