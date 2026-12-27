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
  console.log('Luna definition tests passed');
};
