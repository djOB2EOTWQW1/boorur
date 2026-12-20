//! Versioned local rules. Text is preserved independently of switches and site exclusions.
use crate::{
    AppPaths,
    config::{read_settings, replace_settings},
};
use booru_core::{
    SiteId,
    blacklist::{ActiveRules, Expression, MAX_RULES, Rule, RuleId, Scope, SyntaxError, duplicates},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    sync::Arc,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RulesError {
    #[error("invalid rules document")]
    Invalid,
    #[error("invalid rule on line {line}: {source}")]
    Syntax { line: usize, source: SyntaxError },
    #[error("too many rules")]
    Limit,
    #[error("rules changed since editing began")]
    Conflict,
    #[error("could not access rules")]
    Io(#[from] std::io::Error),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    next_id: u64,
    globals_off: BTreeSet<String>,
    sections: Vec<Section>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Section {
    // An empty key denotes the global section and cannot be a SiteId.
    site: String,
    text: String,
    states: Vec<State>,
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
struct State {
    id: u64,
    enabled: bool,
    except: BTreeSet<String>,
}

fn parse(text: &str) -> Result<Vec<(&str, Expression)>, RulesError> {
    let mut expressions = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if let Some(expr) = Expression::parse(line).map_err(|source| RulesError::Syntax {
            line: i + 1,
            source,
        })? {
            if expressions.len() >= MAX_RULES {
                return Err(RulesError::Limit);
            }
            expressions.push((line, expr));
        }
    }
    Ok(expressions)
}

#[derive(Clone)]
pub struct RuleDocument {
    revision: Arc<()>,
    next_id: u64,
    globals_off: BTreeSet<String>,
    texts: Vec<(Scope, String)>,
    rules: Vec<Rule>,
}

impl RuleDocument {
    /// LF-separated exchange text for one scope, including comments and empty lines.
    pub fn text(&self, scope: &Scope) -> &str {
        self.texts
            .iter()
            .find(|(s, _)| s == scope)
            .map_or("", |(_, text)| text)
    }
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }
    pub fn active(&self, site: &SiteId) -> ActiveRules {
        ActiveRules::new(site.clone(), self.globals(site), &self.rules)
    }
    pub fn duplicates(&self) -> Vec<(RuleId, RuleId)> {
        duplicates(&self.rules)
    }
    pub fn globals(&self, site: &SiteId) -> bool {
        !self.globals_off.contains(site.as_str())
    }
    pub fn set_globals(&mut self, site: &SiteId, enabled: bool) {
        if enabled {
            self.globals_off.remove(site.as_str());
        } else {
            self.globals_off.insert(site.to_string());
        }
    }
    fn find(&mut self, id: RuleId) -> Result<&mut Rule, RulesError> {
        self.rules
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or(RulesError::Invalid)
    }
    pub fn set_enabled(&mut self, id: RuleId, enabled: bool) -> Result<(), RulesError> {
        self.find(id)?.enabled = enabled;
        Ok(())
    }
    pub fn exclude(&mut self, id: RuleId, site: &SiteId, excluded: bool) -> Result<(), RulesError> {
        let rule = self.find(id)?;
        if rule.scope != Scope::Global {
            return Err(RulesError::Invalid);
        }
        if excluded {
            rule.except.insert(site.clone());
        } else {
            rule.except.remove(site);
        }
        Ok(())
    }

    /// Parse the entire replacement first. Reserve exact lines before matching
    /// equivalent expressions, so a reformatted duplicate cannot steal another ID.
    pub fn set_text(&mut self, scope: Scope, text: &str) -> Result<(), RulesError> {
        let text = text.replace("\r\n", "\n");
        let entries = parse(&text)?;
        let old: Vec<_> = self.rules.iter().filter(|r| r.scope == scope).collect();
        if self.rules.len() - old.len() + entries.len() > MAX_RULES {
            return Err(RulesError::Limit);
        }
        let mut exact: HashMap<_, VecDeque<_>> = HashMap::new();
        for ((line, _), rule) in parse(self.text(&scope))?.into_iter().zip(&old) {
            exact.entry(line).or_default().push_back(*rule);
        }
        let mut matched: Vec<_> = entries
            .iter()
            .map(|(line, _)| exact.get_mut(line)?.pop_front())
            .collect();
        let used: HashSet<_> = matched.iter().flatten().map(|r| r.id).collect();
        let mut equivalent: HashMap<_, VecDeque<_>> = HashMap::new();
        for r in old {
            if !used.contains(&r.id) {
                equivalent.entry(&r.expression).or_default().push_back(r)
            }
        }
        let mut next = self.next_id;
        let mut replacement = Vec::new();
        for ((_, expression), prior) in entries.into_iter().zip(matched.drain(..)) {
            if let Some(r) = prior.or_else(|| equivalent.get_mut(&expression)?.pop_front()) {
                replacement.push(r.clone());
            } else {
                let id = RuleId(next);
                next = next.checked_add(1).ok_or(RulesError::Limit)?;
                replacement.push(Rule {
                    id,
                    enabled: true,
                    except: HashSet::new(),
                    scope: scope.clone(),
                    expression,
                });
            }
        }
        self.next_id = next;
        self.rules.retain(|r| r.scope != scope);
        self.rules.extend(replacement);
        self.texts.retain(|(s, _)| *s != scope);
        self.texts.push((scope, text));
        // Global reasons always precede local ones, even after editing.
        self.texts.sort_by_key(|(s, _)| *s != Scope::Global);
        self.rules.sort_by_key(|r| r.scope != Scope::Global);
        Ok(())
    }

    fn decode(file: File) -> Result<Self, RulesError> {
        if file.version != 1 || file.next_id == 0 {
            return Err(RulesError::Invalid);
        }
        let site = |s: &str| SiteId::new(s).map_err(|_| RulesError::Invalid);
        for s in &file.globals_off {
            site(s)?;
        }
        let mut rules = Vec::new();
        let mut texts = Vec::new();
        let mut ids = HashSet::new();
        let mut scopes = HashSet::new();
        for section in file.sections {
            let scope = if section.site.is_empty() {
                Scope::Global
            } else {
                Scope::Site(site(&section.site)?)
            };
            if !scopes.insert(scope.clone()) {
                return Err(RulesError::Invalid);
            }
            let entries = parse(&section.text)?;
            if entries.len() != section.states.len() {
                return Err(RulesError::Invalid);
            }
            if rules.len() + entries.len() > MAX_RULES {
                return Err(RulesError::Limit);
            }
            for ((_, expression), state) in entries.into_iter().zip(section.states) {
                if state.id == 0
                    || state.id >= file.next_id
                    || !ids.insert(state.id)
                    || (scope != Scope::Global && !state.except.is_empty())
                {
                    return Err(RulesError::Invalid);
                }
                let except = state
                    .except
                    .iter()
                    .map(|s| site(s))
                    .collect::<Result<_, _>>()?;
                rules.push(Rule {
                    id: RuleId(state.id),
                    scope: scope.clone(),
                    expression,
                    enabled: state.enabled,
                    except,
                });
            }
            texts.push((scope, section.text));
        }
        rules.sort_by_key(|r| r.scope != Scope::Global);
        Ok(Self {
            revision: Arc::new(()),
            next_id: file.next_id,
            globals_off: file.globals_off,
            texts,
            rules,
        })
    }
    fn encode(&self) -> File {
        let sections = self
            .texts
            .iter()
            .map(|(scope, text)| {
                let site = match scope {
                    Scope::Global => String::new(),
                    Scope::Site(s) => s.to_string(),
                };
                let states = self
                    .rules
                    .iter()
                    .filter(|r| r.scope == *scope)
                    .map(|r| State {
                        id: r.id.0,
                        enabled: r.enabled,
                        except: r.except.iter().map(ToString::to_string).collect(),
                    })
                    .collect();
                Section {
                    site,
                    text: text.clone(),
                    states,
                }
            })
            .collect();
        File {
            version: 1,
            next_id: self.next_id,
            globals_off: self.globals_off.clone(),
            sections,
        }
    }
}

/// Share one store across editors. A failed edit never publishes its snapshot.
pub struct RuleStore {
    paths: AppPaths,
    original: Option<Vec<u8>>,
    current: RuleDocument,
}
impl RuleStore {
    pub fn open(paths: &AppPaths) -> Result<Self, RulesError> {
        let original = read_settings(&paths.rules_file())?;
        let file = match &original {
            None => File {
                version: 1,
                next_id: 1,
                globals_off: BTreeSet::new(),
                sections: vec![],
            },
            Some(bytes) => serde_json::from_slice(bytes).map_err(|_| RulesError::Invalid)?,
        };
        Ok(Self {
            paths: paths.clone(),
            original,
            current: RuleDocument::decode(file)?,
        })
    }
    pub fn current(&self) -> &RuleDocument {
        &self.current
    }
    pub fn draft(&self) -> RuleDocument {
        self.current.clone()
    }
    pub fn save(&mut self, mut draft: RuleDocument) -> Result<(), RulesError> {
        let path = self.paths.rules_file();
        if !Arc::ptr_eq(&draft.revision, &self.current.revision)
            || read_settings(&path)? != self.original
        {
            return Err(RulesError::Conflict);
        }
        let bytes = serde_json::to_vec_pretty(&draft.encode()).map_err(|_| RulesError::Invalid)?;
        replace_settings(&self.paths, &path, &bytes)?;
        draft.revision = Arc::new(());
        self.current = draft;
        self.original = Some(bytes);
        Ok(())
    }
}
