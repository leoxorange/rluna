//! Named type variables refine Luna's existing per-call inference.
//! Concrete trail applications expand into distinct records before resolution.
use crate::ast::{Signature, TypeAnnKind, TypeName};
use crate::diag::{Diagnostic, ErrorKind, Span};
use crate::lexer::{Token, TokenKind as K};
use std::collections::HashMap;

// Only specializations of the bundled Result with built-in arguments
// have the same identity in every source file.
pub const SHARED_RESULT: &str = "Result$$";

fn error(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(ErrorKind::TypeError, span, message.into())
}

pub fn bind(
    names: &[String],
    sig: Option<&mut Signature>,
    span: Span,
) -> Result<Vec<(String, usize, usize)>, Diagnostic> {
    let mut found = vec![];
    if names.is_empty() {
        return Ok(found);
    }
    let sig = sig.ok_or_else(|| error(span, "generic functions require a signature"))?;
    for (slot, ann) in sig.params.iter_mut().chain(sig.ret.iter_mut()).enumerate() {
        let mut inner = ann;
        let mut depth = 0;
        loop {
            match &mut inner.kind {
                TypeAnnKind::Array(a) => {
                    inner = a;
                    depth += 1;
                }
                TypeAnnKind::Name(name) if names.contains(name) => {
                    found.push((name.clone(), slot, depth));
                    *name = "Any".into();
                    break;
                }
                _ => break,
            }
        }
    }
    for name in names {
        if !found
            .iter()
            .any(|(n, i, _)| n == name && *i < sig.params.len())
        {
            return Err(error(
                span,
                format!("cannot infer `{name}` from the parameters"),
            ));
        }
    }
    // Infer the actual result; the checker verifies its relationship to
    // argument types after checking the body (including early returns).
    if found.iter().any(|(_, i, _)| *i == sig.params.len()) {
        sig.ret = None;
    }
    Ok(found)
}

fn arguments(ts: &[Token]) -> Result<(Vec<String>, usize), Diagnostic> {
    let mut names = vec![];
    let mut i = 2;
    loop {
        let Some(Token {
            kind: K::Ident(n), ..
        }) = ts.get(i)
        else {
            return Err(error(ts[0].span, "expected a named type argument"));
        };
        names.push(n.clone());
        i += 1;
        match ts.get(i).map(|t| &t.kind) {
            Some(K::Gt) => return Ok((names, i + 1)),
            Some(K::Comma) => i += 1,
            _ => {
                return Err(error(
                    ts[0].span,
                    "expected `,` or `>` after a type argument",
                ));
            }
        }
    }
}

pub fn expand(tokens: Vec<Token>) -> Result<Vec<Token>, Diagnostic> {
    let mut templates = HashMap::new();
    let mut body = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].kind == K::Trail
            && tokens[i].at_col0
            && tokens.get(i + 2).is_some_and(|t| t.kind == K::Lt)
            && let K::Ident(name) = &tokens[i + 1].kind
        {
            let (params, n) = arguments(&tokens[i + 1..])?;
            let start = i + 1 + n;
            let mut end = start;
            while end < tokens.len() && !tokens[end].at_col0 && tokens[end].kind != K::Eof {
                end += 1;
            }
            let mut template = tokens[i..i + 2].to_vec();
            template.extend_from_slice(&tokens[start..end]);
            if params
                .iter()
                .enumerate()
                .any(|(i, p)| params[..i].contains(p) || TypeName::parse(p).is_some())
                || templates.insert(name.clone(), (params, template)).is_some()
            {
                return Err(error(
                    tokens[i + 1].span,
                    "duplicate generic trail, repeated or reserved type parameter",
                ));
            }
            i = end;
        } else {
            body.push(tokens[i].clone());
            i += 1;
        }
    }
    // Load the optional, typed Result template only if it is used. Anchor
    // generated diagnostics at the specialization in the user's file.
    let builtin_result = !templates.contains_key("Result");
    if builtin_result
        && let Some(pair) = body.windows(2).find(|p| {
            matches!(&p[0].kind,K::Ident(n) if n == "Result")
                && p[1].kind == K::Lt
                && p[0].span.end == p[1].span.start
        })
    {
        let mut source = crate::lexer::lex(include_str!("std/result.luna"))?;
        source.pop(); // EOF
        let (params, n) = arguments(&source[1..])?;
        source.drain(2..1 + n);
        for t in &mut source {
            t.span = pair[0].span;
        }
        templates.insert("Result".into(), (params, source));
    }
    if templates.is_empty() {
        return Ok(body);
    }
    let eof = body.pop().unwrap();
    let mut instances = std::collections::HashSet::new();
    let mut out = vec![];
    let mut i = 0;
    while i < body.len() {
        let mut token = body[i].clone();
        if let K::Ident(name) = &token.kind
            && let Some((params, template)) = templates.get(name)
            && body
                .get(i + 1)
                .is_some_and(|t| t.kind == K::Lt && t.span.start == token.span.end)
        {
            let (mut args, n) = arguments(&body[i..])?;
            if args.len() != params.len() {
                return Err(error(
                    token.span,
                    format!("expected {} type arguments for {name}", params.len()),
                ));
            }
            for a in &mut args {
                if let Some(ty) = TypeName::parse(a) {
                    *a = ty.as_str().into();
                }
            }
            let concrete = if builtin_result
                && name == "Result"
                && args.iter().all(|a| TypeName::parse(a).is_some())
            {
                format!("{SHARED_RESULT}{}", args.join("$"))
            } else {
                format!("{name}${}", args.join("$"))
            };
            if instances.insert(concrete.clone()) {
                if instances.len() > 1024 {
                    return Err(error(token.span, "too many generic trail instances"));
                }
                let mut newline = token.clone();
                newline.kind = K::Newline;
                newline.at_col0 = false;
                body.push(newline);
                for (k, t) in template.iter().enumerate() {
                    let mut t = t.clone();
                    if k == 1 {
                        t.kind = K::Ident(concrete.clone());
                    } else if let K::Ident(n) = &t.kind
                        && let Some(p) = params.iter().position(|p| p == n)
                    {
                        t.kind = K::Ident(args[p].clone());
                    }
                    body.push(t);
                }
            }
            token.kind = K::Ident(concrete);
            i += n;
        } else {
            i += 1;
        }
        out.push(token);
    }
    out.push(eof);
    Ok(out)
}
