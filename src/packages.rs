//! Offline source packages. The same resolver drives compilation, listing
//! and export, so a distributable snapshot uses exactly the pinned graph.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const FILE: &str = "luna.pkg";
pub const HELP: &str =
    "lunac pkg init NAME [VERSION] | add DIRECTORY | remove NAME | list | pack NEW_DIRECTORY";
type Fallible<T> = Result<T, String>;

#[derive(Clone)]
struct Package {
    dir: PathBuf,
    name: String,
    version: String,
    deps: BTreeMap<String, (String, PathBuf)>,
}

fn valid(name: &str, version: &str) -> Fallible<()> {
    let mut chars = name.chars();
    if !chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        || version.split('.').count() != 3
        || version
            .split('.')
            .any(|p| p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit()))
    {
        return Err(format!("invalid package name or version: {name} {version}"));
    }
    Ok(())
}

impl Package {
    fn read(dir: &Path) -> Fallible<Self> {
        let path = dir.join(FILE);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut lines = text
            .lines()
            .filter(|s| !s.trim().is_empty() && !s.starts_with('#'));
        let Some((name, version)) = lines.next().and_then(|s| s.split_once(' ')) else {
            return Err(format!("expected NAME VERSION in {}", path.display()));
        };
        valid(name, version)?;
        let mut deps = BTreeMap::new();
        for line in lines {
            let mut parts = line.splitn(3, ' ');
            let (Some(dep), Some(pin), Some(folder)) = (parts.next(), parts.next(), parts.next())
            else {
                return Err(format!("invalid dependency in {}: {line}", path.display()));
            };
            valid(dep, pin)?;
            if folder.is_empty()
                || deps
                    .insert(dep.into(), (pin.into(), folder.into()))
                    .is_some()
            {
                return Err(format!("duplicate or empty dependency {dep}"));
            }
        }
        Ok(Self {
            dir: dir.to_owned(),
            name: name.into(),
            version: version.into(),
            deps,
        })
    }

    fn save(&self) -> Fallible<()> {
        let mut text = format!("{} {}\n", self.name, self.version);
        for (name, (version, folder)) in &self.deps {
            text.push_str(&format!("{name} {version} {}\n", folder.display()));
        }
        fs::write(self.dir.join(FILE), text).map_err(|e| e.to_string())
    }

    fn visit(
        &self,
        graph: &mut BTreeMap<String, Package>,
        stack: &mut Vec<String>,
    ) -> Fallible<()> {
        stack.push(self.name.clone());
        for (name, (pin, rel)) in &self.deps {
            if stack.contains(name) {
                return Err(format!("dependency cycle through {name}"));
            }
            let folder = self
                .dir
                .join(rel)
                .canonicalize()
                .map_err(|e| format!("{name}: {e}"))?;
            let dep = Self::read(&folder)?;
            if name != &dep.name || &dep.version != pin {
                return Err(format!(
                    "expected {name} {pin}, found {} {}",
                    dep.name, dep.version
                ));
            }
            if let Some(old) = graph.get(name) {
                if old.dir != folder {
                    return Err(format!("conflicting sources for {name}"));
                }
                continue;
            }
            if !folder.join(format!("{name}.luna")).is_file() {
                return Err(format!("missing {name}.luna in {}", folder.display()));
            }
            dep.visit(graph, stack)?;
            graph.insert(name.clone(), dep);
        }
        stack.pop();
        Ok(())
    }
    fn resolve(&self) -> Fallible<BTreeMap<String, Package>> {
        let mut graph = BTreeMap::new();
        self.visit(&mut graph, &mut Vec::new())?;
        Ok(graph)
    }

    fn export(&self, dest: &Path, root: bool) -> Fallible<()> {
        fs::create_dir(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        let mut copy = self.clone();
        copy.dir = dest.into();
        for (name, (_, dir)) in &mut copy.deps {
            *dir = if root {
                format!("vendor/{name}").into()
            } else {
                format!("../{name}").into()
            };
        }
        copy.save()?;
        copy_sources(&self.dir, dest, &self.name, root)
    }
}

// Keep directory selection identical when validating a destination
// and when collecting sources. Never recurse into the export itself.
fn source_directory(folder: &Path, namespace: &str, root: bool) -> bool {
    folder.file_name().is_some_and(|name| {
        name == namespace || (root && folder.join(name).with_extension("luna").is_file())
    })
}

fn copy_sources(dir: &Path, dest: &Path, namespace: &str, root: bool) -> Fallible<()> {
    for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = item.map_err(|e| e.to_string())?;
        let file = entry.path();
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let target = dest.join(entry.file_name());
        if kind.is_file()
            && file.extension().is_some_and(|ext| ext == "luna")
            && (root || file.file_stem().is_some_and(|n| n == namespace))
        {
            fs::copy(&file, &target).map_err(|e| e.to_string())?;
        } else if kind.is_dir() && source_directory(&file, namespace, root) {
            copy_tree(&file, &target)?;
        }
    }
    Ok(())
}

fn copy_tree(dir: &Path, dest: &Path) -> Fallible<()> {
    fs::create_dir(dest).map_err(|e| e.to_string())?;
    for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = item.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let target = dest.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        }
        if kind.is_file() && entry.path().extension().is_some_and(|e| e == "luna") {
            fs::copy(entry.path(), target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn dependencies(dir: &Path) -> Fallible<BTreeMap<String, PathBuf>> {
    if !dir.join(FILE).is_file() {
        return Ok(BTreeMap::new());
    }
    Ok(Package::read(dir)?
        .resolve()?
        .into_iter()
        .map(|(n, p)| (n, p.dir))
        .collect())
}

pub fn command(args: &[String]) -> Fallible<()> {
    let dir = std::env::current_dir().map_err(|e| e.to_string())?;
    let Some((cmd, rest)) = args.split_first() else {
        return Err(HELP.into());
    };
    if cmd == "init" && (1..=2).contains(&rest.len()) {
        let name = rest[0].clone();
        let version = rest.get(1).cloned().unwrap_or_else(|| "0.1.0".into());
        valid(&name, &version)?;
        if dir.join(FILE).exists() {
            return Err("luna.pkg already exists".into());
        }
        return Package {
            dir,
            name,
            version,
            deps: BTreeMap::new(),
        }
        .save();
    }
    let mut pkg = Package::read(&dir)?;
    match (cmd.as_str(), rest) {
        ("add", [source]) => {
            if source.contains(['\n', '\r']) {
                return Err("invalid dependency path".into());
            }
            let dep = Package::read(&dir.join(source))?;
            pkg.deps.insert(dep.name, (dep.version, source.into()));
            pkg.resolve()?;
            pkg.save()
        }
        ("remove", [name]) => {
            pkg.deps
                .remove(name)
                .ok_or_else(|| format!("not a dependency: {name}"))?;
            pkg.save()
        }
        ("list", []) => {
            for dep in pkg.resolve()?.values() {
                println!("{} {} {}", dep.name, dep.version, dep.dir.display());
            }
            Ok(())
        }
        ("pack", [target]) => {
            let graph = pkg.resolve()?;
            let dest = dir.join(target);
            let parent = dest
                .parent()
                .ok_or("invalid destination")?
                .canonicalize()
                .map_err(|e| e.to_string())?;
            for (i, source) in std::iter::once(&pkg).chain(graph.values()).enumerate() {
                let root = source.dir.canonicalize().map_err(|e| e.to_string())?;
                if let Ok(relative) = parent.strip_prefix(&root)
                    && let Some(first) = relative.iter().next()
                    && source_directory(&root.join(first), &source.name, i == 0)
                {
                    return Err("choose a destination outside package source folders".into());
                }
            }
            pkg.export(&dest, true)?;
            let vendor = dest.join("vendor");
            fs::create_dir(&vendor).map_err(|e| e.to_string())?;
            for dep in graph.values() {
                dep.export(&vendor.join(&dep.name), false)?;
            }
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}
