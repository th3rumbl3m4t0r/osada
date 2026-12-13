//! Modules' permissions (Round 52): a matrix over the OU tree for each module, built in (a
//! module instance of node control, `module:<name>`) or outside (a program signing in with
//! osada, `app:<client>`). The owner: "a matrix of permissions pegged to the directory
//! structure, so if there is a module for user creation the module can get permissions and
//! delegated permissions so those can be followed as well."
//!
//! - **own**: what the module may do by itself, with a module key (`osm_…`, made in admin →
//!   modules; kept as its sha256 in the root's directory);
//! - **acting for a person** (Round 53, the owner's choice): one switch per module, "acts for the
//!   signed-in person" (an osada token of its OIDC client). It then has exactly that person's
//!   permissions on the same OUs, nothing set per OU; optionally narrowed by a cap, the same
//!   everywhere ("the person's rights, minus …"). Kept as a follow grant at the root
//!   (rbac::Mode::Follow, its permissions the cap). Round 52's per-OU delegated grants no longer
//!   count; the matrix shows any left, and saving the row clears them.
//!
//! Own grants follow the tree as roles do (rbac::origins says which grant gives each permission,
//! "followed"). Giving them takes roles-grant where they are given and holding each permission
//! given or taken there; the switch takes roles-grant at the root and holding there what it lets
//! the module do (all but the cap). Every action of a module is in the admin log with the module and how it
//! acted (Actor::via). The module API (web.rs, /api/module/v1/…) is what modules act through.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{Inner, Node, Via, admin::Actor, sha256_hex};
use crate::{
    directory::{self, DIRECTORY, DirOp, ModuleKey, User, random_hex},
    placement::OuId,
    rbac::{self, Grant, Mode, Perm, Subject},
};

fn grants_in(inner: &Inner) -> impl Fn(OuId) -> Vec<Grant> + '_ {
    move |o| inner.dirs.get(&o).map(|d| d.state.grants.values().cloned().collect()).unwrap_or_default()
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Node {
    /// What `actor` may do in `ou`: a person's permissions; a module's own; or, a module acting for
    /// a person, what both may.
    pub(super) fn actor_perms(&self, actor: &Actor, ou: OuId) -> BTreeSet<Perm> {
        Self::actor_perms_in(&self.lock(), actor, ou)
    }

    pub(super) fn actor_perms_in(inner: &Inner, actor: &Actor, ou: OuId) -> BTreeSet<Perm> {
        match &actor.via {
            None => Self::perms_in(inner, &actor.user, ou),
            Some(v) => {
                let p = &inner.cluster.state().placement;
                let m = rbac::module_perms_at(p, ou, &v.module, v.mode, grants_in(inner));
                match v.mode {
                    Mode::Own => m,
                    Mode::Delegated | Mode::Follow => match rbac::follows(p, &v.module, grants_in(inner)) {
                        Some(cap) => rbac::follow_perms(&Self::perms_in(inner, &actor.user, ou), &cap),
                        None => BTreeSet::new(),
                    },
                }
            }
        }
    }

    /// Whether `id` names a module there is: an instance of node control, or a program of osada's
    /// sign-in.
    pub fn module_known(&self, id: &str) -> bool {
        let st = self.cluster_state();
        match id.split_once(':') {
            Some(("module", m)) => st.placement.modules.contains_key(m),
            Some(("app", c)) => st.oidc_clients.contains_key(c),
            _ => false,
        }
    }

    fn may_read_somewhere(&self, viewer: &User) -> Result<(), String> {
        if self.may_somewhere(viewer, Perm::DirectoryRead) {
            return Ok(());
        }
        Err("you cannot read the directory anywhere".into())
    }

    /// The modules, each with how many grants it has and its keys; the OU tree; the permissions.
    pub fn modules(&self, viewer: &User) -> Result<Value, String> {
        self.may_read_somewhere(viewer)?;
        let inner = self.lock();
        let st = inner.cluster.state();
        let p = &st.placement;
        let follow = |id: &str| rbac::follows(p, id, grants_in(&inner)).map(|c| c.into_iter().map(super::perm_name).collect::<Vec<_>>());
        let grants: Vec<(OuId, Grant)> = inner.dirs.iter().flat_map(|(o, d)| d.state.grants.values().map(move |g| (*o, g.clone()))).collect();
        let keys: Vec<ModuleKey> = inner.dirs.values().flat_map(|d| d.state.module_keys.values().cloned()).collect();
        let row = |id: String, kind: &str, title: String, about: String| {
            let mine = |g: &Grant| matches!(&g.subject, Subject::Module { id: x } if *x == id);
            json!({
                "id": id, "kind": kind, "title": title, "about": about,
                "grants": grants.iter().filter(|(_, g)| mine(g) && g.mode == Mode::Own).count(),
                "follows": follow(&id).is_some(), "cap": follow(&id).unwrap_or_default(),
                "keys": keys.iter().filter(|k| k.module == id).map(|k| json!({ "id": k.id, "name": k.name, "created": k.created })).collect::<Vec<_>>(),
            })
        };
        let mut out: Vec<Value> = p
            .modules
            .iter()
            .map(|(name, m)| row(format!("module:{name}"), "module", if m.title.is_empty() { name.clone() } else { m.title.clone() }, format!("{:?}", m.kind).to_lowercase()))
            .collect();
        out.extend(st.oidc_clients.keys().map(|c| row(format!("app:{c}"), "app", c.clone(), "a program signing in with osada".into())));
        // grants of modules gone since: shown, so they can be taken back
        let mut gone: BTreeSet<String> = BTreeSet::new();
        for (_, g) in &grants {
            if let Subject::Module { id } = &g.subject {
                if !out.iter().any(|r| r["id"] == *id.as_str()) {
                    gone.insert(id.clone());
                }
            }
        }
        out.extend(gone.into_iter().map(|id| row(id.clone(), "gone", id, "no longer there".into())));
        let ous: Vec<Value> = p
            .ous
            .iter()
            .map(|(id, o)| json!({ "id": id.0, "path": p.ou_path(*id), "parent": o.parent.map(|x| x.0), "depth": p.path(*id).map(|v| v.len()).unwrap_or(1) - 1 }))
            .collect();
        let perms: Vec<Value> = Perm::ALL.iter().map(|&x| json!({ "name": super::perm_name(x) })).collect();
        Ok(json!({ "modules": out, "ous": ous, "perms": perms, "root": p.root().map(|r| r.0) }))
    }

    /// Module `id`'s matrix: OU by OU, what it is given there and what it may do there by itself
    /// with where each comes from; whether it acts for the signed-in person and its cap; with
    /// `user`, OU by OU what that person has and so what the module gets for them.
    pub fn module_matrix(&self, viewer: &User, id: &str, user: Option<&str>) -> Result<Value, String> {
        self.may_read_somewhere(viewer)?;
        if !rbac::module_id_ok(id) {
            return Err(format!("{id:?} is not a module"));
        }
        let person = match user.filter(|u| !u.is_empty()) {
            Some(u) => Some(self.find_user(u).or_else(|| self.find_user_by_name(u)).ok_or("no such user")?),
            None => None,
        };
        let known = self.module_known(id);
        let inner = self.lock();
        let p = &inner.cluster.state().placement;
        let name = |x: Perm| super::perm_name(x);
        let cap = rbac::follows(p, id, grants_in(&inner));
        let mut rows = Vec::new();
        for &ou in p.ous.keys() {
            if !Self::perms_in(&inner, viewer, ou).contains(&Perm::DirectoryRead) {
                continue;
            }
            let here = |mode: Mode| -> Vec<String> {
                inner
                    .dirs
                    .get(&ou)
                    .map(|d| d.state.grants.values().filter(|g| g.mode == mode && matches!(&g.subject, Subject::Module { id: x } if x == id)).flat_map(|g| g.gives()).map(name).collect())
                    .unwrap_or_default()
            };
            let traced = |mode: Mode| -> Vec<Value> {
                rbac::origins(p, ou, id, mode, grants_in(&inner))
                    .into_iter()
                    .map(|(perm, from, grant)| json!({ "perm": name(perm), "from": p.ou_path(from), "from_id": from.0, "grant": grant }))
                    .collect()
            };
            let mut row = json!({
                "ou": ou.0, "path": p.ou_path(ou),
                "here": { "own": here(Mode::Own) },
                "own": traced(Mode::Own),
                // Round 52's per-OU delegated grants: no longer counted, shown to be cleared
                "old_delegated": here(Mode::Delegated),
            });
            if let Some(u) = &person {
                let a = Actor { user: u.clone(), sid: String::new(), addr: String::new(), via: Some(Via { module: id.into(), mode: Mode::Follow }) };
                let theirs = Self::perms_in(&inner, u, ou);
                row["for_user"] = json!({
                    "may": Self::actor_perms_in(&inner, &a, ou).into_iter().map(name).collect::<Vec<_>>(),
                    "user_has": theirs.into_iter().map(name).collect::<Vec<_>>(),
                });
            }
            rows.push(row);
        }
        let follow = json!({ "on": cap.is_some(), "cap": cap.unwrap_or_default().into_iter().map(name).collect::<Vec<_>>() });
        Ok(json!({ "module": id, "known": known, "follow": follow, "user": person.map(|u| json!({ "id": u.id, "name": u.name })), "rows": rows }))
    }

    /// What module `id` is given in `ou` by itself, instead of what it had there (Round 52's
    /// delegated grants there are cleared too; the follow switch is not touched).
    pub async fn set_module_perms(self: &std::sync::Arc<Self>, actor: &Actor, id: &str, ou: OuId, own: Vec<Perm>) -> Result<(), String> {
        if !rbac::module_id_ok(id) {
            return Err(format!("{id:?} is not a module"));
        }
        let old: Vec<Grant> = self
            .lock()
            .dirs
            .get(&ou)
            .map(|d| d.state.grants.values().filter(|g| g.mode != Mode::Follow && matches!(&g.subject, Subject::Module { id: x } if x == id)).cloned().collect())
            .unwrap_or_default();
        let wanted = !own.is_empty();
        if wanted && !self.module_known(id) {
            return Err(format!("there is no module {id}"));
        }
        let root = self.root_ou();
        let mine = self.actor_perms(actor, ou);
        if !mine.contains(&Perm::RolesGrant) {
            return Err(format!("you cannot give permissions in {}", self.ou_path(ou)));
        }
        let touched: BTreeSet<Perm> = own.iter().copied().chain(old.iter().filter(|g| g.mode == Mode::Own).flat_map(|g| g.gives())).collect();
        for &perm in &touched {
            if perm == Perm::ClusterManage && ou != root {
                return Err(format!("{} is given at the root only", super::perm_name(perm)));
            }
            if !mine.contains(&perm) {
                return Err(format!("you do not have {} in {} yourself", super::perm_name(perm), self.ou_path(ou)));
            }
        }
        let dir = directory::directory_of(ou);
        for g in &old {
            let op = serde_json::to_value(DirOp::Revoke { id: g.id.clone() }).map_err(|e| e.to_string())?;
            self.submit(dir, DIRECTORY, op, &actor.label()).await?;
        }
        let perms: Vec<Perm> = own.iter().copied().collect::<BTreeSet<_>>().into_iter().collect();
        if !perms.is_empty() {
            let g = Grant { id: random_hex(8), role: rbac::CUSTOM.into(), subject: Subject::Module { id: id.into() }, perms, mode: Mode::Own };
            let op = serde_json::to_value(DirOp::Grant { grant: g }).map_err(|e| e.to_string())?;
            self.submit(dir, DIRECTORY, op, &actor.label()).await?;
        }
        let names = |v: &[Perm]| v.iter().map(|&x| super::perm_name(x)).collect::<Vec<_>>();
        self.log_admin(actor, "module_permissions_set", json!({ "module": id, "scope": self.ou_path(ou), "own": names(&own) }));
        Ok(())
    }

    /// Whether module `id` acts for the signed-in person (`on`), with exactly their permissions
    /// minus `cap`, everywhere. A follow grant at the root; roles-grant there, and holding there
    /// what it lets the module do (all but the cap) before and after.
    pub async fn set_module_follow(self: &std::sync::Arc<Self>, actor: &Actor, id: &str, on: bool, cap: Vec<Perm>) -> Result<(), String> {
        if !rbac::module_id_ok(id) {
            return Err(format!("{id:?} is not a module"));
        }
        if on && !self.module_known(id) {
            return Err(format!("there is no module {id}"));
        }
        let root = self.root_ou();
        let old: Vec<Grant> = self
            .lock()
            .dirs
            .get(&root)
            .map(|d| d.state.grants.values().filter(|g| g.mode == Mode::Follow && matches!(&g.subject, Subject::Module { id: x } if x == id)).cloned().collect())
            .unwrap_or_default();
        let mine = self.actor_perms(actor, root);
        if !mine.contains(&Perm::RolesGrant) {
            return Err("you cannot give permissions at the root".into());
        }
        let cap: BTreeSet<Perm> = cap.into_iter().collect();
        let lets = |c: &BTreeSet<Perm>| Perm::ALL.iter().copied().filter(|p| !c.contains(p)).collect::<BTreeSet<_>>();
        let mut touched: BTreeSet<Perm> = if on { lets(&cap) } else { BTreeSet::new() };
        for g in &old {
            touched.extend(lets(&g.perms.iter().copied().collect()));
        }
        if let Some(p) = touched.iter().find(|p| !mine.contains(p)) {
            return Err(format!("you do not have {} at the root yourself: cap it", super::perm_name(*p)));
        }
        let dir = directory::directory_of(root);
        for g in &old {
            let op = serde_json::to_value(DirOp::Revoke { id: g.id.clone() }).map_err(|e| e.to_string())?;
            self.submit(dir, DIRECTORY, op, &actor.label()).await?;
        }
        if on {
            let g = Grant { id: random_hex(8), role: rbac::CUSTOM.into(), subject: Subject::Module { id: id.into() }, perms: cap.iter().copied().collect(), mode: Mode::Follow };
            let op = serde_json::to_value(DirOp::Grant { grant: g }).map_err(|e| e.to_string())?;
            self.submit(dir, DIRECTORY, op, &actor.label()).await?;
        }
        let cap: Vec<String> = cap.into_iter().map(super::perm_name).collect();
        self.log_admin(actor, "module_follow_set", json!({ "module": id, "acts_for_person": on, "cap": cap }));
        Ok(())
    }

    /// A new key for module `id` to act with by itself: shown once (roles-grant at the root).
    pub async fn new_module_key(self: &std::sync::Arc<Self>, actor: &Actor, id: &str, name: &str) -> Result<Value, String> {
        let root = self.root_ou();
        self.require(actor, Perm::RolesGrant, root)?;
        if !self.module_known(id) {
            return Err(format!("there is no module {id}"));
        }
        let secret = format!("osm_{}", random_hex(32));
        let key = ModuleKey { id: random_hex(8), module: id.into(), name: name.trim().chars().take(100).collect(), hash: sha256_hex(&secret), created: now() };
        let op = serde_json::to_value(DirOp::ModuleKey { key: key.clone() }).map_err(|e| e.to_string())?;
        self.submit(directory::directory_of(root), DIRECTORY, op, &actor.label()).await?;
        self.log_admin(actor, "module_key_made", json!({ "module": id, "key": key.id, "key_name": key.name }));
        Ok(json!({ "id": key.id, "key": secret }))
    }

    pub async fn drop_module_key(self: &std::sync::Arc<Self>, actor: &Actor, kid: &str) -> Result<(), String> {
        let root = self.root_ou();
        self.require(actor, Perm::RolesGrant, root)?;
        let (ou, key) = {
            let inner = self.lock();
            inner.dirs.iter().find_map(|(o, d)| d.state.module_keys.get(kid).map(|k| (*o, k.clone()))).ok_or("no such key")?
        };
        let op = serde_json::to_value(DirOp::DropModuleKey { id: kid.into() }).map_err(|e| e.to_string())?;
        self.submit(directory::directory_of(ou), DIRECTORY, op, &actor.label()).await?;
        self.log_admin(actor, "module_key_dropped", json!({ "module": key.module, "key": kid, "key_name": key.name }));
        Ok(())
    }

    /// The module a key is, acting by itself.
    pub fn module_actor(&self, secret: &str, addr: &str) -> Option<Actor> {
        if !secret.starts_with("osm_") {
            return None;
        }
        let h = sha256_hex(secret);
        let key = self.lock().dirs.values().find_map(|d| d.state.module_keys.values().find(|k| k.hash == h).cloned())?;
        if !self.module_known(&key.module) {
            return None;
        }
        let user = User {
            id: key.module.clone(),
            name: key.module.clone(),
            display: key.name.clone(),
            ou: self.root_ou(),
            admin: false,
            disabled: false,
            outside: String::new(),
            mailbox: None,
        };
        Some(Actor { user, sid: format!("key:{}", key.id), addr: addr.into(), via: Some(Via { module: key.module, mode: Mode::Own }) })
    }

    /// A program acting for `user`, by the token osada gave its client (what it may: the person's
    /// permissions if it follows them, minus its cap; else nothing).
    pub fn delegated_actor(&self, user: User, client: &str, addr: &str) -> Actor {
        Actor { user, sid: format!("app:{client}"), addr: addr.into(), via: Some(Via { module: format!("app:{client}"), mode: Mode::Follow }) }
    }

    /// Who the module API is talking to, and what it may do where.
    pub fn module_whoami(&self, actor: &Actor) -> Value {
        let inner = self.lock();
        let p = &inner.cluster.state().placement;
        let may: Vec<Value> = p
            .ous
            .keys()
            .filter_map(|&o| {
                let s = Self::actor_perms_in(&inner, actor, o);
                (!s.is_empty()).then(|| json!({ "ou": o.0, "path": p.ou_path(o), "perms": s.into_iter().map(super::perm_name).collect::<Vec<_>>() }))
            })
            .collect();
        let v = actor.via.as_ref();
        let follows = v.filter(|v| v.mode != Mode::Own).map(|v| rbac::follows(p, &v.module, grants_in(&inner)));
        json!({
            "module": v.map(|v| v.module.clone()), "mode": v.map(|v| if v.mode == Mode::Own { "own" } else { "for_person" }),
            "user": v.filter(|v| v.mode != Mode::Own).map(|_| json!({ "id": actor.user.id, "name": actor.user.name })),
            "acts_for_person": follows.as_ref().map(|f| f.is_some()),
            "cap": follows.flatten().map(|c| c.into_iter().map(super::perm_name).collect::<Vec<_>>()),
            "may": may,
        })
    }

    /// The users of `ou`, for a module that may read the directory there.
    pub fn module_users(&self, actor: &Actor, ou: OuId) -> Result<Value, String> {
        self.require(actor, Perm::DirectoryRead, ou)?;
        let inner = self.lock();
        let users: Vec<Value> = inner
            .dirs
            .get(&ou)
            .map(|d| d.state.users.values().map(|u| json!({ "id": u.id, "name": u.name, "display": u.display, "disabled": u.disabled })).collect())
            .unwrap_or_default();
        Ok(json!({ "ou": ou.0, "users": users }))
    }
}
