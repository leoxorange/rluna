# Luna for Visual Studio Code

## Go to Definition

Place the cursor on a function name and press **F12**, or use Ctrl+click
(Cmd+click on macOS). This works for calls, function values, and functions
imported with `|`. For example, after `| entity#pred > previous`, F12 on
`previous` opens the definition of `pred`. Overloads appear together.

For projects with nested modules, open the folder containing the entry
file in VS Code. The extension looks for linked files from the current
directory up to the workspace folder, using the nearest match. It also
includes the Luna standard library. Lookup uses names without type
inference, so a method call can show several same-named methods in the
current file.

## Syntax highlighting

- definitions (`sum a b = ...`), parameters, borrowed parameters (`@a`) and
  patterns (`(x:xs)`, `[]`);
- trails (`trail Fruit follow Show, Compare:`), their fields and functions,
  and trail names (`Int`, `Fruit`, `Self`) in signatures (`:: Int -> Fruit`);
- links to other files (`| entity > et`, `| entity#pred, next > p, n`);
- native definitions (`native read_line :: String?`) and maybe types in
  signatures (`-> Int?`);
- keywords (`check`, `if`, `else`, `loop`, `in`, `over`, `jump`, `ret`), the most used
  library functions (`echo`, `print`, `len`, `head`, `tail`, `init`, `last`, `reverse`, `copy`,
  `slice`) and
  constants (`true`, `false`, `void`, `PI`, `infinite`);
- strings with their escapes, numbers, comments, fields (`t.name`,
  `(buy 6).name`, `{name = "kiwi"}`) and operators (`++`, `**`, `!!`, `..`,
  `->`, `::`, and `:?` with the trail after it).

It also sets up `#` comments (toggled with Ctrl+/ or Cmd+/), bracket
matching and closing, and indents the line after one that ends with `:` or
`=` (a loop body, the arms of a `check`, a function body).

## Installing

From the repository's root, link the extension into VS Code's extensions
folder, then reload VS Code (Command Palette: "Developer: Reload Window"):

```
ln -s "$PWD/editors/vscode" ~/.vscode/extensions/luna
```

On Windows (in PowerShell, from the repository's root):

```
New-Item -ItemType Junction -Path "$env:USERPROFILE\.vscode\extensions\luna" -Target "$PWD\editors\vscode"
```

Or build a package and install that:

```
cd editors/vscode
npx @vscode/vsce package --allow-missing-repository
code --install-extension luna-0.2.0.vsix
```

## Files

- `package.json` registers the language and packages the standard library.
- `extension.js` provides Go to Definition.
- `syntaxes/luna.tmLanguage.json`: the TextMate grammar that colors the
  code. Scopes follow the usual names (`keyword.control`, `entity.name.type`,
  ...), so every color theme works with it.
- `language-configuration.json`: comments, brackets and indentation.

## Testing

Run the definition tests from the repository root with VS Code installed.

```
code --extensionDevelopmentPath="$PWD/editors/vscode" --extensionTestsPath="$PWD/editors/vscode/test.js" "$PWD/tests/cases"
```
