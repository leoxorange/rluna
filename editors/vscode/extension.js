const vscode = require('vscode');
const path = require('node:path');
const fs = require('node:fs');

// A source checkout uses the compiler's files directly. The VSIX ships a copy.
const source = path.resolve(__dirname, '../../src/std');
const std = vscode.Uri.file(fs.existsSync(source) ? source : path.join(__dirname, 'std'));
const library = ['std.luna', 'stdd.luna', 'gui.luna', 'gui_flex.luna', 'gui_style.luna', 'gui_views.luna', 'tasks.luna'];
const mathExports = new Set(['sqrt', 'abs', 'min', 'max', 'floor', 'round']);

const identifier = /[A-Za-z_]\w*/g;
// Match the same header shapes as Parser::at_def_start, including borrowed
// parameters and array patterns. A comparison (==) never starts a definition.
const header = /^(\s*)(native\s+)?([A-Za-z_]\w*)(<[\w,\s]+>)?((?:\s+@?[A-Za-z_]\w*|\s*\([\w:\s]+\)|\s*\[\s*\])*)\s*(?:::|=(?!=))/;
const cache = new WeakMap();

function location(document, line, start, name) {
  return new vscode.Location(document.uri, new vscode.Range(line, start, line, start + name.length));
}

function parseLink(text, line, index) {
  // Only a # adjacent to the path selects names. A spaced # is a comment.
  const link = /^\|\s*([A-Za-z_]\w*(?:\s*\/\s*[A-Za-z_]\w*)*)/.exec(text);
  if (!link) return;
  const module = link[1].replace(/\s/g, '');
  const end = link[0].length;
  const rest = text.slice(end).replace(/\s#.*/, '');
  const alias = rest.indexOf('>');
  const names = [...rest.matchAll(identifier)];
  if (!rest.startsWith('#')) {
    index.modules.set(names[0]?.[0] ?? module.split('/').pop(), module);
    return;
  }
  const picked = names.filter(m => alias < 0 || m.index < alias);
  const aliases = names.slice(picked.length);
  picked.forEach((name, i) => {
    const target = { module, name: name[0] };
    index.imports.set(aliases[i]?.[0] ?? name[0], target);
    for (const token of [name, aliases[i]]) {
      if (token) index.links.set(line + ':' + (end + token.index), target);
    }
  });
}

function indexDocument(document) {
  const previous = cache.get(document);
  if (previous?.version === document.version) return previous;
  const index = {
    version: document.version, modules: new Map(), imports: new Map(), links: new Map(),
    definitions: [], scopes: []
  };
  let trail;
  let scope;
  for (let line = 0; line < document.lineCount; line++) {
    const text = document.lineAt(line).text;
    if (/^\s*(?:#|$)/.test(text)) continue;
    if (text.startsWith('|')) {
      parseLink(text, line, index);
      continue;
    }
    if (/^\S/.test(text)) {
      trail = /^trail\s+(\w+)/.exec(text)?.[1];
      if (trail) scope = undefined;
    }
    const match = header.exec(text);
    if (match) {
      const [, indent, native, name, types, params] = match;
      const start = indent.length + (native?.length ?? 0);
      const target = location(document, line, start, name);
      if (!indent || native || (trail && params)) {
        scope = { trail, indent: start, bindings: [] };
        const privateFunction = name.startsWith('_');
        index.definitions.push({
          name: privateFunction ? name.slice(1) : name, privateFunction,
          trail: native ? undefined : trail, target
        });
        for (const param of params.matchAll(identifier)) {
          const column = start + name.length + (types?.length ?? 0) + param.index;
          scope.bindings.push({ name: param[0], target: location(document, line, column, param[0]) });
        }
      } else if (scope && !params && start > scope.indent) {
        scope.bindings.push({ name, target, local: true });
      }
    }
    index.scopes[line] = scope;
  }
  cache.set(document, index);
  return index;
}

function definitions(index, name, trail, external = false) {
  return index.definitions.filter(d =>
    d.name === name && d.trail === trail && !(external && d.privateFunction)
  ).map(d => d.target);
}

function bindingAt(scope, name, position) {
  if (!scope) return;
  for (let i = scope.bindings.length - 1; i >= 0; i--) {
    const binding = scope.bindings[i];
    if (binding.name !== name) continue;
    const start = binding.target.range.start;
    if (!binding.local || start.line < position.line || start.isEqual(position)) return binding.target;
  }
}

async function open(uri) {
  let document;
  try {
    // VS Code returns the live buffer, including any unsaved edits.
    document = await vscode.workspace.openTextDocument(uri);
  } catch {
    return undefined;
  }
  return indexDocument(document);
}

async function linked(document, { module, name }, token) {
  // Luna links start at the entry file's directory, even from a nested
  // module. Try enclosing directories up to the current workspace folder.
  const untitled = document.uri.scheme === 'untitled';
  const root = untitled ? vscode.workspace.workspaceFolders?.[0]?.uri
                        : vscode.workspace.getWorkspaceFolder(document.uri)?.uri;
  const base = module.split('/').pop();
  let folder = untitled ? root : vscode.Uri.joinPath(document.uri, '..');
  while (folder && !token.isCancellationRequested) {
    for (const file of [module + '.luna', module + '/' + base + '.luna']) {
      const index = await open(vscode.Uri.joinPath(folder, file));
      if (index) return definitions(index, name, undefined, true);
    }
    if (!root || folder.path === root.path) break;
    const parent = vscode.Uri.joinPath(folder, '..');
    if (parent.path === folder.path) break;
    folder = parent;
  }
  if (!['math', 'http', 'fs', 'path', 'json'].includes(module) || token.isCancellationRequested) return [];
  const file = module === 'math' && mathExports.has(name) ? 'std.luna' : module + '.luna';
  const index = await open(vscode.Uri.joinPath(std, file));
  return index ? definitions(index, name, undefined, true) : [];
}

async function provideDefinition(document, position, token) {
  const { line } = position;
  const text = document.lineAt(line).text;
  const range = document.getWordRangeAtPosition(position, /\b[A-Za-z_]\w*/);
  if (!range) return;
  const name = document.getText(range);
  const index = indexDocument(document);
  if (text.startsWith('|')) {
    const link = index.links.get(line + ':' + range.start.character);
    return link && linked(document, link, token);
  }

  // Skip strings (including escaped quotes) and comments without losing
  // the UTF-16 offsets used by the editor.
  for (const m of text.matchAll(/"(?:\\.|[^"\\])*"?|#.*/g)) {
    if (m.index <= range.start.character && range.start.character < m.index + m[0].length) return;
  }
  const before = text.slice(0, range.start.character);
  const scope = index.scopes[line];
  if (before.endsWith('.') && !before.endsWith('..')) {
    const prefix = /(?<!\.)\b([A-Za-z_]\w*)\.$/.exec(before)?.[1];
    const module = index.modules.get(prefix);
    if (module && !bindingAt(scope, prefix, range.start)) {
      return linked(document, { module, name }, token);
    }
    // Without type inference, offer all matching methods in this file.
    return index.definitions.filter(d => d.trail && d.name === name).map(d => d.target);
  }

  const binding = bindingAt(scope, name, range.start);
  if (binding) return binding;
  const member = /^\.([A-Za-z_]\w*)/.exec(text.slice(range.end.character));
  if (member && index.modules.has(name)) {
    return linked(document, { module: index.modules.get(name), name: member[1] }, token);
  }
  if (scope?.trail) {
    const methods = definitions(index, name, scope.trail);
    if (methods.length) return methods;
  }
  const local = definitions(index, name);
  if (local.length) return local;
  const imported = index.imports.get(name);
  if (imported) return linked(document, imported, token);
  const results = [];
  for (const file of library) {
    if (token.isCancellationRequested) return;
    const other = await open(vscode.Uri.joinPath(std, file));
    if (other) results.push(...definitions(other, name, undefined, true));
  }
  return results;
}

exports.activate = context => {
  context.subscriptions.push(vscode.languages.registerDefinitionProvider('luna', { provideDefinition }));
};
