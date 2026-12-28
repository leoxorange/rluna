// Run with VS Code's --extensionTestsPath and tests/cases as the workspace.
const assert = require('node:assert/strict');
const vscode = require('vscode');

async function lookup(document, fragment, word) {
  const offset = document.getText().indexOf(fragment);
  assert.ok(offset >= 0 && fragment.includes(word), fragment);
  const position = document.positionAt(offset + fragment.lastIndexOf(word) + 1);
  return vscode.commands.executeCommand(
    'vscode.executeDefinitionProvider', document.uri, position
  );
}

async function check(document, fragment, word, expected) {
  const locations = await lookup(document, fragment, word);
  const actual = [];
  for (const { uri, range } of locations) {
    const target = await vscode.workspace.openTextDocument(uri);
    const file = uri.scheme === 'untitled' ? 'buffer' : uri.path.split('/').pop();
    actual.push([file, range.start.line + 1, range.start.character, target.getText(range)]);
  }
  assert.deepEqual(actual, expected, fragment);
}

// The standard library can grow without changing the navigation tests.
async function checkLibrary(document, fragment, name, file, count) {
  const locations = await lookup(document, fragment, name);
  assert.equal(locations.length, count, fragment);
  for (const { uri, range } of locations) {
    const target = await vscode.workspace.openTextDocument(uri);
    assert.ok(uri.path.endsWith('/' + file), uri.path);
    assert.equal(target.getText(range), name);
    const header = target.lineAt(range.start.line).text;
    assert.ok(header.startsWith(name + ' ') || header.startsWith('native ' + name + ' '), header);
  }
}

exports.run = async () => {
  const root = vscode.workspace.workspaceFolders[0].uri;
  const open = file => vscode.workspace.openTextDocument(vscode.Uri.joinPath(root, file));
  const main = await open('linking.luna');
  assert.equal(main.languageId, 'luna');
  await vscode.extensions.getExtension('luna.luna').activate();
  await check(main, 'sum 1 2', 'sum', [['linking.luna', 9, 0, 'sum']]);
  await check(main, 'geo.area', 'area', [['geometry.luna', 4, 0, 'area']]);
  await check(main, 'geo.area', 'geo', [['geometry.luna', 4, 0, 'area']]);
  await check(main, 'geo.unit', 'unit', [['geometry.luna', 6, 0, 'unit']]);
  await check(main, 'util.sum', 'sum', [['util.luna', 8, 0, 'sum']]);
  await check(main, 'hello "luna"', 'hello', [['util.luna', 6, 0, 'greet']]);
  await check(main, 'hello, twice', 'twice', [['util.luna', 5, 0, 'double']]);
  await check(main, '#greet, double', 'greet', [['util.luna', 6, 0, 'greet']]);
  await check(await open('links/geometry.luna'), 'double (w', 'double', [['util.luna', 5, 0, 'double']]);
  await check(await open('links/util/util.luna'), 'geo.area', 'area', [['geometry.luna', 4, 0, 'area']]);
  const helpers = await open('links/visibility.luna');
  await check(helpers, 'map twice', 'twice', [['visibility.luna', 6, 0, '_twice']]);
  await check(helpers, 'advance x = step', 'step', [['visibility.luna', 13, 4, '_step']]);
  const caller = await vscode.workspace.openTextDocument({
    language: 'luna', content: '| links/visibility > v\n| links/visibility#twice > alias\nmain = v.twice 2'
  });
  await check(caller, '#twice', 'twice', []);
  await check(caller, '> alias', 'alias', []);
  await check(caller, 'v.twice', 'twice', []);

  const buffer = await vscode.workspace.openTextDocument({ language: 'luna', content: [
    'total [] = 0',
    'total (x:xs) = x + total xs',
    'apply @total = total 2',
    'trail Test:',
    '    run n :: Int -> Int = n',
    'main =',
    '    echo "a\\"# total" # total',
    '    echo (Test {}).run 3',
    '    f = total',
    '    f [1, 2]',
    '    echo unknown_function',
    '    echo "🌙#" + total [3]',
    '    echo record.total',
    '    echo f == total'
  ].join('\n') });
  const both = [['buffer', 1, 0, 'total'], ['buffer', 2, 0, 'total']];
  await check(buffer, 'total xs', 'total', both);
  await check(buffer, 'f = total', 'total', both);
  await check(buffer, 'total 2', 'total', [['buffer', 3, 7, 'total']]);
  await check(buffer, 'total"', 'total', []);
  await check(buffer, '" # total', 'total', []);
  await check(buffer, ').run', 'run', [['buffer', 5, 4, 'run']]);
  await check(buffer, 'f [1', 'f', [['buffer', 9, 4, 'f']]);
  await check(buffer, 'unknown_function', 'unknown_function', []);
  await check(buffer, '🌙#" + total', 'total', both);
  await check(buffer, 'record.total', 'total', []);
  await check(buffer, 'f == total', 'total', both);
  const edit = new vscode.WorkspaceEdit();
  edit.insert(buffer.uri, new vscode.Position(0, 0), '# unsaved edit\n');
  assert.ok(await vscode.workspace.applyEdit(edit));
  await check(buffer, 'total xs', 'total', [['buffer', 2, 0, 'total'], ['buffer', 3, 0, 'total']]);
  const std = await vscode.workspace.openTextDocument({
    language: 'luna', content: '| math > m\nmain = echo (m.sqrt (m.clamp 4 0 3))'
  });
  await checkLibrary(std, 'm.sqrt', 'sqrt', 'std.luna', 2);
  await checkLibrary(std, 'm.clamp', 'clamp', 'math.luna', 1);
  await checkLibrary(std, 'echo', 'echo', 'std.luna', 2);
  const gui = await vscode.workspace.openTextDocument({
    language: 'luna', content: 'view = row 12 [label "Hello", select ["A"] 0 (\\state x -> state)]'
  });
  await checkLibrary(gui, 'row 12', 'row', 'gui_flex.luna', 1);
  await checkLibrary(gui, 'select [', 'select', 'gui_views.luna', 1);
  const helpersHidden = await vscode.workspace.openTextDocument({
    language: 'luna', content: '| http\nmain = echo (http.endpoint "x")\ntest = gui_pick true 1 0'
  });
  await check(helpersHidden, 'http.endpoint', 'endpoint', []);
  await check(helpersHidden, 'gui_pick true', 'gui_pick', []);
  const web = await vscode.workspace.openTextDocument({
    language: 'luna', content: '| http\nmain = echo http.get "http://localhost/"'
  });
  await checkLibrary(web, 'http.get', 'get', 'http.luna', 1);
  const io = await vscode.workspace.openTextDocument({
    language: 'luna', content: '| fs\n| path\n| json\nmain = echo (json.parse (fs.read (path.join "." "data")).value)\njob = delay 10\nshow = table'
  });
  await checkLibrary(io, 'json.parse', 'parse', 'json.luna', 1);
  await checkLibrary(io, 'fs.read', 'read', 'fs.luna', 1);
  await checkLibrary(io, 'path.join', 'join', 'path.luna', 1);
  await checkLibrary(io, 'delay 10', 'delay', 'tasks.luna', 1);
  await checkLibrary(io, 'table', 'table', 'gui_views.luna', 1);
  console.log('Luna definition tests passed');
};
