//! Authorisation (§10.5): roles over parts of the OU tree.
//!
//! A grant gives a subject (a user, or a group: a function such as "EMEA
//! helpdesk") a role over one OU and everything below it. It is kept in that
//! OU's directory, so it replicates with it and every node can check it
//! locally. What someone may do in an OU is the union of the roles granted to
//! them, and to the groups they are in, on the way from the root down to it.
//! Data in collections (files, mail, …) takes the OU of its account or
//! shared space, so a role over `/AMER/US` reaches all of it there
//! (`data-read`: eDiscovery).
//!
//! Some permissions concern the whole cluster (node control, handovers, the
//! settings); they only come from a grant at the root.
//!
//! Modules (Round 52): a module instance of node control (`module:<name>`) or
//! a program signing in with osada (`app:<client>`) is a subject too. Its
//! grants name permissions one by one (the role `custom`) and say how it uses
//! them: **own** (it acts by itself, with a module key). Own grants follow the
//! OU tree as roles do, and each permission can be traced to the grant that
//! gives it (`origins`).
//!
//! Round 53 (the owner: "if a user has admin on some OU the module would give
//! them the same permission on the same objects"): acting for a signed-in
//! person is one switch per module, a **follow** grant at the root. The module
//! then has exactly that person's permissions, OU by OU, nothing set per OU;
//! the grant's permissions are a cap, taken away everywhere ("the person's
//! rights, minus …"). Round 52's per-OU delegated grants no longer count.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::placement::{OuId, Placement};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Perm {
    /// Node control, handovers, the cluster's settings; from the root only.
    ClusterManage,
    /// Make OUs below, rename them, place their domains (links).
    OuManage,
    /// An OU's security: tier 0, second factor, where its secrets are kept.
    OuSecurity,
    /// See users and groups, their roles and sign-ins' outline.
    DirectoryRead,
    /// Make and change users and groups, and who is in a group.
    DirectoryManage,
    /// Set users' passwords.
    PasswordSet,
    /// Disable and enable accounts, end their sessions.
    AccountLock,
    /// Give and take roles: only roles whose permissions one holds there.
    RolesGrant,
    /// Read the authentication and admin logs about the accounts.
    LogsRead,
    /// Read the accounts' data: files, mail, … (eDiscovery).
    DataRead,
}

impl Perm {
    pub const ALL: [Perm; 10] = [
        Perm::ClusterManage,
        Perm::OuManage,
        Perm::OuSecurity,
        Perm::DirectoryRead,
        Perm::DirectoryManage,
        Perm::PasswordSet,
        Perm::AccountLock,
        Perm::RolesGrant,
        Perm::LogsRead,
        Perm::DataRead,
    ];
}

pub struct Role {
    pub name: &'static str,
    pub about: &'static str,
    pub perms: &'static [Perm],
}

use Perm::*;

/// The predefined roles.
pub const ROLES: &[Role] = &[
    Role { name: "admin", about: "everything, over its OUs", perms: &Perm::ALL },
    Role {
        name: "infrastructure-admin",
        about: "node control, handovers, log settings (granted at the root)",
        perms: &[ClusterManage, DirectoryRead],
    },
    Role {
        name: "security-admin",
        about: "OU security (tier 0, second factor, secrets), locking accounts, the logs",
        perms: &[DirectoryRead, OuSecurity, AccountLock, LogsRead],
    },
    Role { name: "user-admin", about: "users and groups, their passwords", perms: &[DirectoryRead, DirectoryManage, PasswordSet, AccountLock] },
    Role { name: "ou-admin", about: "the OU tree below and where its domains go", perms: &[DirectoryRead, OuManage] },
    Role { name: "auditor", about: "reads the directory and the logs", perms: &[DirectoryRead, LogsRead] },
    Role { name: "reader", about: "reads the directory and the OU settings", perms: &[DirectoryRead] },
    Role {
        name: "ediscovery-reader",
        about: "reads the accounts' data: files, mail, … as those modules come",
        perms: &[DirectoryRead, DataRead],
    },
];

pub fn role(name: &str) -> Option<&'static Role> {
    ROLES.iter().find(|r| r.name == name)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Subject {
    User { id: String },
    Group { id: String },
    /// `module:<instance>` or `app:<OIDC client>` (Round 52)
    Module { id: String },
}

/// How a module uses a grant (Round 52).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// by itself (a module key)
    #[default]
    Own,
    /// for the signed-in person: Round 52's per-OU grants, no longer counted (Round 53)
    Delegated,
    /// acts for the signed-in person with exactly their permissions; the grant's permissions are
    /// taken away (a cap); at the root only (Round 53)
    Follow,
}

impl Mode {
    pub fn is_own(&self) -> bool {
        *self == Mode::Own
    }
}

/// Permissions named one by one (modules' grants).
pub const CUSTOM: &str = "custom";

/// A role for a subject, over the OU whose directory keeps the grant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub id: String,
    pub role: String,
    pub subject: Subject,
    /// the role `custom`: these permissions
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub perms: Vec<Perm>,
    /// a module's grant: own or delegated
    #[serde(default, skip_serializing_if = "Mode::is_own")]
    pub mode: Mode,
}

impl Grant {
    /// What the grant gives.
    pub fn gives(&self) -> Vec<Perm> {
        if self.role == CUSTOM {
            return self.perms.clone();
        }
        role(&self.role).map(|r| r.perms.to_vec()).unwrap_or_default()
    }
}

/// Whether `id` names a module (`module:<instance>`) or a program (`app:<client>`).
pub fn module_id_ok(id: &str) -> bool {
    let Some((kind, name)) = id.split_once(':') else { return false };
    matches!(kind, "module" | "app")
        && !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// What module `id` may do in `ou` used as `mode`, by the grants on the way from the root.
pub fn module_perms_at(p: &Placement, ou: OuId, id: &str, mode: Mode, grants_in: impl Fn(OuId) -> Vec<Grant>) -> BTreeSet<Perm> {
    origins(p, ou, id, mode, grants_in).into_iter().map(|(perm, _, _)| perm).collect()
}

/// Whether module `id` acts for the signed-in person (a follow grant at the root), and if so the
/// permissions taken away from what the person may (the cap).
pub fn follows(p: &Placement, id: &str, grants_in: impl Fn(OuId) -> Vec<Grant>) -> Option<BTreeSet<Perm>> {
    let root = p.root()?;
    let me = Subject::Module { id: id.to_string() };
    grants_in(root).into_iter().find(|g| g.subject == me && g.mode == Mode::Follow).map(|g| g.perms.into_iter().collect())
}

/// What a module following a person may do where the person may do `theirs`: theirs minus the cap.
pub fn follow_perms(theirs: &BTreeSet<Perm>, cap: &BTreeSet<Perm>) -> BTreeSet<Perm> {
    theirs.difference(cap).copied().collect()
}

/// Where each of module `id`'s permissions in `ou` comes from: (permission, the OU of the
/// grant, the grant), the nearest to the root first.
pub fn origins(p: &Placement, ou: OuId, id: &str, mode: Mode, grants_in: impl Fn(OuId) -> Vec<Grant>) -> Vec<(Perm, OuId, String)> {
    let Ok(path) = p.path(ou) else { return Vec::new() };
    let me = Subject::Module { id: id.to_string() };
    let mut out: Vec<(Perm, OuId, String)> = Vec::new();
    for (i, o) in path.iter().enumerate() {
        for g in grants_in(*o) {
            if g.subject != me || g.mode != mode {
                continue;
            }
            for perm in g.gives() {
                if (perm != ClusterManage || i == 0) && !out.iter().any(|(x, _, _)| *x == perm) {
                    out.push((perm, *o, g.id.clone()));
                }
            }
        }
    }
    out
}

/// What `subjects` (a user and the groups it is in) may do in `ou`, given
/// the grants each OU keeps.
pub fn perms_at(p: &Placement, ou: OuId, subjects: &[Subject], grants_in: impl Fn(OuId) -> Vec<Grant>) -> BTreeSet<Perm> {
    let Ok(path) = p.path(ou) else { return BTreeSet::new() };
    let mut out = BTreeSet::new();
    for (i, o) in path.iter().enumerate() {
        for g in grants_in(*o) {
            if !subjects.contains(&g.subject) {
                continue;
            }
            out.extend(g.gives().into_iter().filter(|&perm| perm != ClusterManage || i == 0));
        }
    }
    out
}

/// Whether a change of node control from `old` to `new` stays within what
/// `may` allows, part by part. Everything needs `cluster-manage` (at the root) but what is named
/// here (Round 66: whatever is added to node control later is the root's until somebody says
/// otherwise): a new OU, a new name, a storage limit or new links need `ou-manage` there (for a new
/// OU, at its parent); tier 0, the second factor, the secrets and the length of sign-ins need
/// `ou-security` on the OU; another place in the tree needs both and `roles-grant`, where it is and
/// where it goes (who holds roles over it, and the factors asked for, come from above); a static
/// site of its own folder needs `ou-manage` in its OU.
pub fn check_change(old: &Placement, new: &Placement, may: impl Fn(Perm, OuId) -> bool) -> Result<(), String> {
    let root = old.ous.iter().find(|(_, o)| o.parent.is_none()).map(|(id, _)| *id).ok_or("no root OU")?;
    // sites (D-U28) are the OU's; every other module, certificates, nodes and defaults the root's
    use crate::placement::{Module, ModuleKind};
    let infra = |p: &Placement| {
        let mut p = p.clone();
        p.ous.clear();
        p.modules.retain(|_, m| m.kind != ModuleKind::WEB);
        p
    };
    if infra(old) != infra(new) && !may(ClusterManage, root) {
        return Err("changing the nodes, the defaults, certificates or modules needs infrastructure rights at the root".into());
    }
    if !may(ClusterManage, root) {
        let web = |p: &Placement| p.modules.iter().filter(|(_, m)| m.kind == ModuleKind::WEB).map(|(k, _)| k.clone()).collect::<Vec<_>>();
        let mut names = web(old);
        names.extend(web(new));
        names.sort();
        names.dedup();
        for name in names {
            let (o, n) = (old.modules.get(&name), new.modules.get(&name));
            if o == n {
                continue;
            }
            let site = |m: Option<&Module>| m.and_then(|m| m.site.clone());
            if site(o).is_some_and(|s| s.infra()) || site(n).is_some_and(|s| s.infra()) {
                return Err(format!("site {name}: a container, an upstream, routes or a link to an osada folder need infrastructure rights at the root"));
            }
            // a name a certificate of the cluster is for is given to a site by who gives those
            let had = site(o).map(|s| s.names).unwrap_or_default();
            for host in site(n).map(|s| s.names).unwrap_or_default().iter().filter(|h| !had.contains(h)) {
                if old.certs.values().any(|c| c.names.contains(host)) {
                    return Err(format!("site {name}: a certificate of the cluster is for {host}; giving that name to a site needs infrastructure rights at the root"));
                }
            }
            for s in [site(o), site(n)].into_iter().flatten() {
                if !may(OuManage, s.ou.unwrap_or(root)) {
                    return Err(format!("site {name}: changing it needs ou-manage in its OU"));
                }
            }
        }
    }
    // A new OU under another new one: the rights that count are those at the
    // nearest OU that exists already.
    let anchor = |mut at: OuId| -> Option<OuId> {
        for _ in 0..=new.ous.len() {
            if old.ous.contains_key(&at) {
                return Some(at);
            }
            at = new.ous.get(&at)?.parent?;
        }
        None
    };
    for (id, n) in &new.ous {
        let name = &n.name;
        match old.ous.get(id) {
            None => {
                let parent = n.parent.and_then(anchor).ok_or("an OU that hangs nowhere")?;
                if !may(OuManage, parent) {
                    return Err(format!("making OU {name} there needs ou-manage on its parent"));
                }
                if (n.tier0 || n.second_factor || n.secrets.is_some() || n.session_days.is_some()) && !may(OuSecurity, parent) {
                    return Err(format!("the security settings of OU {name} need ou-security"));
                }
            }
            Some(o) => {
                if (o.name != n.name || o.links != n.links || o.storage_limit != n.storage_limit) && !may(OuManage, *id) {
                    return Err(format!("renaming OU {name}, placing its domains or its storage limit needs ou-manage there"));
                }
                if o.parent != n.parent {
                    let to = n.parent.and_then(anchor).ok_or("an OU that hangs nowhere")?;
                    if [OuManage, OuSecurity, RolesGrant].iter().any(|p| !may(*p, *id) || !may(*p, to)) {
                        return Err(format!("moving OU {name} needs ou-manage, ou-security and roles-grant on it and on where it goes (roles and factors come from above)"));
                    }
                }
                if (o.tier0, o.second_factor, &o.secrets, o.session_days) != (n.tier0, n.second_factor, &n.secrets, n.session_days) && !may(OuSecurity, *id) {
                    return Err(format!("the security settings of OU {name} need ou-security there"));
                }
                // anything an OU gets later: the root's until it is named above
                let named = crate::placement::Ou {
                    name: n.name.clone(),
                    parent: n.parent,
                    links: n.links.clone(),
                    secrets: n.secrets.clone(),
                    tier0: n.tier0,
                    second_factor: n.second_factor,
                    storage_limit: n.storage_limit,
                    session_days: n.session_days,
                };
                if named != *n && !may(ClusterManage, root) {
                    return Err(format!("this change of OU {name} needs infrastructure rights at the root"));
                }
            }
        }
    }
    for (id, o) in &old.ous {
        if !new.ous.contains_key(id) && !o.parent.is_some_and(|p| may(OuManage, p)) {
            return Err(format!("removing OU {} needs ou-manage on its parent", o.name));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placement::{Node, NodeId, Ou, Role as NodeRole};
    use std::collections::BTreeMap;

    #[test]
    fn modules_get_permissions_own_and_delegated() {
        let p = tree();
        let m = Subject::Module { id: "app:hr".into() };
        let g = |id: &str, perms: Vec<Perm>, mode| Grant { id: id.into(), role: CUSTOM.into(), subject: m.clone(), perms, mode };
        let grants = |o: OuId| match o {
            x if x == EMEA => vec![g("m1", vec![DirectoryRead, DirectoryManage], Mode::Own), g("m2", vec![DirectoryRead, PasswordSet, ClusterManage], Mode::Delegated)],
            x if x == DE => vec![g("m3", vec![AccountLock], Mode::Own)],
            _ => vec![],
        };
        assert_eq!(module_perms_at(&p, DE, "app:hr", Mode::Own, grants), [DirectoryRead, DirectoryManage, AccountLock].into());
        assert!(module_perms_at(&p, ROOT, "app:hr", Mode::Own, grants).is_empty());
        // cluster-manage comes from the root only
        assert_eq!(module_perms_at(&p, DE, "app:hr", Mode::Delegated, grants), [DirectoryRead, PasswordSet].into());
        let o = origins(&p, DE, "app:hr", Mode::Own, grants);
        assert!(o.contains(&(AccountLock, DE, "m3".into())) && o.contains(&(DirectoryRead, EMEA, "m1".into())), "{o:?}");
        assert!(module_perms_at(&p, DE, "app:other", Mode::Own, grants).is_empty());
        // people's roles are not modules'
        assert!(perms_at(&p, DE, &[user("x")], grants).is_empty());
        // Round 53: acting for a person is a follow grant at the root, its permissions the cap
        assert!(follows(&p, "app:hr", grants).is_none(), "per-OU delegated grants do not make it follow");
        let with_follow = |o: OuId| {
            let mut v = grants(o);
            if o == ROOT {
                v.push(g("f1", vec![DirectoryManage], Mode::Follow));
            }
            if o == EMEA {
                v.push(g("f2", vec![], Mode::Follow));
            }
            v
        };
        let cap = follows(&p, "app:hr", with_follow).unwrap();
        assert_eq!(cap, [DirectoryManage].into(), "the root's follow grant only");
        assert!(follows(&p, "app:other", with_follow).is_none());
        let anna: BTreeSet<Perm> = Perm::ALL.into();
        assert_eq!(follow_perms(&anna, &cap).len(), Perm::ALL.len() - 1);
        assert!(!follow_perms(&anna, &cap).contains(&DirectoryManage));
        assert_eq!(follow_perms(&anna, &BTreeSet::new()), anna, "no cap: exactly the person");
        assert!(module_id_ok("module:mail") && module_id_ok("app:hr-sync") && !module_id_ok("hr") && !module_id_ok("user:x") && !module_id_ok("app:"));
    }

    const ROOT: OuId = OuId(1);
    const EMEA: OuId = OuId(2);
    const DE: OuId = OuId(3);
    const CZ: OuId = OuId(4);

    fn tree() -> Placement {
        let mut p = Placement::default();
        p.nodes.insert(NodeId("home".into()), Node::new([NodeRole::Voter, NodeRole::Idp, NodeRole::Store], []));
        p.ous.insert(ROOT, Ou::new("organisation", None));
        p.ous.insert(EMEA, Ou::new("EMEA", Some(ROOT)));
        p.ous.insert(DE, Ou::new("DE", Some(EMEA)));
        p.ous.insert(CZ, Ou::new("CZ", Some(EMEA)));
        p
    }

    fn user(id: &str) -> Subject {
        Subject::User { id: id.into() }
    }

    #[test]
    fn roles_reach_down_not_across() {
        let p = tree();
        let grants: BTreeMap<OuId, Vec<Grant>> = [
            (DE, vec![Grant { id: "g1".into(), role: "user-admin".into(), subject: user("anna"), perms: vec![], mode: Mode::Own }]),
            (EMEA, vec![Grant { id: "g2".into(), role: "auditor".into(), subject: Subject::Group { id: "audit".into() }, perms: vec![], mode: Mode::Own }]),
            (ROOT, vec![Grant { id: "g3".into(), role: "admin".into(), subject: user("root"), perms: vec![], mode: Mode::Own }]),
            (CZ, vec![Grant { id: "g4".into(), role: "admin".into(), subject: user("cz"), perms: vec![], mode: Mode::Own }]),
        ]
        .into();
        let at = |ou, who: &[Subject]| perms_at(&p, ou, who, |o| grants.get(&o).cloned().unwrap_or_default());
        assert!(at(DE, &[user("anna")]).contains(&DirectoryManage));
        assert!(at(CZ, &[user("anna")]).is_empty());
        assert!(at(EMEA, &[user("anna")]).is_empty());
        // Through a group, from above.
        let bob = [user("bob"), Subject::Group { id: "audit".into() }];
        assert!(at(DE, &bob).contains(&LogsRead) && at(CZ, &bob).contains(&LogsRead));
        assert!(!at(DE, &bob).contains(&DirectoryManage));
        // Cluster-wide rights only from the root.
        assert!(at(CZ, &[user("root")]).contains(&ClusterManage));
        assert!(!at(CZ, &[user("cz")]).contains(&ClusterManage));
        assert!(at(CZ, &[user("cz")]).contains(&RolesGrant));
    }

    #[test]
    fn node_control_changes_are_checked_part_by_part() {
        let old = tree();
        // An ou-admin of /EMEA/DE: below DE yes, below CZ no, nodes no.
        let de_admin = |perm: Perm, ou: OuId| perm == OuManage && ou == DE;
        let mut new = old.clone();
        new.ous.insert(OuId(5), Ou::new("Berlin", Some(DE)));
        check_change(&old, &new, de_admin).unwrap();
        let mut new = old.clone();
        new.ous.insert(OuId(5), Ou::new("City", Some(CZ)));
        assert!(check_change(&old, &new, de_admin).is_err());
        let mut new = old.clone();
        new.nodes.insert(NodeId("edge".into()), Node::default());
        assert!(check_change(&old, &new, de_admin).is_err());
        // Security settings need ou-security, not ou-manage.
        let mut new = old.clone();
        new.ous.get_mut(&DE).unwrap().tier0 = true;
        assert!(check_change(&old, &new, de_admin).is_err());
        check_change(&old, &new, |perm, ou| perm == OuSecurity && ou == DE).unwrap();
        // Nothing changed: nothing needed.
        check_change(&old, &old, |_, _| false).unwrap();
        // Round 66: whatever is not the OU tree or a static site is the root's, named or not
        let root_only = |perm: Perm, ou: OuId| !(perm == ClusterManage && ou == ROOT);
        let nid = NodeId("home".into());
        let changes: [(&str, Box<dyn Fn(&mut Placement)>); 6] = [
            ("web", Box::new(|p| p.web.authority = Some(NodeId("home".into())))),
            ("link_rules", Box::new(|p| p.link_rules = serde_json::from_value(serde_json::json!([{ "a": "home", "b": "x" }])).unwrap_or_default())),
            ("storage_groups", Box::new(|p| drop(p.storage_groups.insert("g".into(), serde_json::from_value(serde_json::json!({ "nodes": ["home"], "data": 1, "parity": 1 })).unwrap())))),
            ("files_service", Box::new(|p| p.files_service.nodes.push(NodeId("home".into())))),
            ("web_ou", Box::new(|p| p.web_ou = Some(DE))),
            ("defaults", Box::new(|p| drop(p.defaults.insert(crate::placement::Domain::Files, NodeId("home".into()))))),
        ];
        assert!(old.nodes.contains_key(&nid));
        for (what, change) in changes {
            let mut new = old.clone();
            change(&mut new);
            if what == "link_rules" && new == old {
                continue;
            }
            assert!(new != old, "{what}: nothing changed in the test");
            assert!(check_change(&old, &new, root_only).is_err(), "{what} without cluster-manage");
            check_change(&old, &new, |p, _| p == ClusterManage).unwrap();
        }
        // moved: roles and factors come from above, so who moves it holds those too, at both ends
        let mut new = old.clone();
        new.ous.get_mut(&DE).unwrap().parent = Some(ROOT);
        assert!(check_change(&old, &new, |p, _| p == OuManage).is_err());
        assert!(check_change(&old, &new, |p, o| p == OuManage || (matches!(p, OuSecurity | RolesGrant) && o == DE)).is_err());
        check_change(&old, &new, |p, _| matches!(p, OuManage | OuSecurity | RolesGrant)).unwrap();
        // Several levels at once count from where they hang on.
        let mut new = old.clone();
        new.ous.insert(OuId(5), Ou::new("Berlin", Some(DE)));
        new.ous.insert(OuId(6), Ou::new("Mitte", Some(OuId(5))));
        check_change(&old, &new, de_admin).unwrap();
        new.ous.insert(OuId(7), Ou::new("Brno", Some(CZ)));
        new.ous.insert(OuId(8), Ou::new("Centre", Some(OuId(7))));
        assert!(check_change(&old, &new, de_admin).is_err());
    }
}


#[cfg(test)]
mod site_rights {
    use super::*;
    use crate::{
        placement::{Module, ModuleKind, Node, NodeId, Ou, OuId, Placement, Role},
        sites::{Container, Content, Front, Route, Site},
    };

    /// D-U28: a site's OU decides who changes it; containers, routes and certificates the root.
    #[test]
    fn sites_are_the_ous() {
        let (root, lab) = (OuId(1), OuId(2));
        let mut p = Placement::default();
        p.nodes.insert(NodeId("n".into()), Node::new([Role::EdgeHttp, Role::Worker], []));
        p.ous.insert(root, Ou::new("organisation", None));
        p.ous.insert(lab, Ou::new("lab", Some(root)));
        let site = |ou: Option<OuId>, content: Content| {
            let mut m = Module::new(ModuleKind::WEB, "", NodeId("n".into()));
            m.site = Some(Site { names: vec!["a.example.org".into()], exposed_on: vec![], content, routes: vec![], front: Front::Tls, ou, ..Default::default() });
            m
        };
        let lab_admin = |perm: Perm, ou: OuId| perm == OuManage && ou == lab;
        let root_admin = |_: Perm, _: OuId| true;
        let with = |name: &str, m: Module| {
            let mut q = p.clone();
            q.modules.insert(name.into(), m);
            q
        };
        // a static site in lab: lab's admin may make, change and remove it
        let a = with("a", site(Some(lab), Content::default()));
        assert!(check_change(&p, &a, lab_admin).is_ok());
        let mut b = a.clone();
        b.modules.get_mut("a").unwrap().site.as_mut().unwrap().names.push("b.example.org".into());
        assert!(check_change(&a, &b, lab_admin).is_ok());
        assert!(check_change(&a, &p, lab_admin).is_ok());
        // not into the root, nor the root's sites
        let mut c = a.clone();
        c.modules.get_mut("a").unwrap().site.as_mut().unwrap().ou = None;
        assert!(check_change(&a, &c, lab_admin).is_err());
        assert!(check_change(&p, &with("r", site(None, Content::default())), lab_admin).is_err());
        // an osada folder (somebody's files): the root's, to link, to change and to take away
        let link = Content::Static { spa: false, link: Some(crate::sites::Link { user: "anna".into(), group: None, share: None, path: "/".into() }), not_found: None };
        let l = with("a", site(Some(lab), link));
        assert!(check_change(&p, &l, lab_admin).is_err() && check_change(&a, &l, lab_admin).is_err() && check_change(&l, &a, lab_admin).is_err());
        assert!(check_change(&p, &l, root_admin).is_ok());
        // a name one of the cluster's certificates is for
        let mut q = p.clone();
        q.certs.insert("mail".into(), crate::acme::CertSpec { names: vec!["a.example.org".into()], issuer: NodeId("n".into()), copies: vec![] });
        let mut r = q.clone();
        r.modules.insert("a".into(), site(Some(lab), Content::default()));
        assert!(check_change(&q, &r, lab_admin).is_err() && check_change(&q, &r, root_admin).is_ok());
        // a container or routes: the root's
        let cont = Content::Container(Container { image: "x/y:1".into(), port: 80, volumes: vec![], env: Default::default(), folders: vec![], egress: None });
        assert!(check_change(&p, &with("k", site(Some(lab), cont.clone())), lab_admin).is_err());
        assert!(check_change(&p, &with("k", site(Some(lab), cont)), root_admin).is_ok());
        let mut r = a.clone();
        r.modules.get_mut("a").unwrap().site.as_mut().unwrap().routes.push(Route { prefix: "/api/".into(), upstream: "http://127.0.0.1:9".into() });
        assert!(check_change(&a, &r, lab_admin).is_err());
        // certificates: the root's
        let mut cert = p.clone();
        cert.certs.insert("x".into(), crate::acme::CertSpec { names: vec!["a.example.org".into()], issuer: NodeId("n".into()), copies: vec![] });
        assert!(check_change(&p, &cert, lab_admin).is_err());
        assert!(check_change(&p, &cert, root_admin).is_ok());
    }
}
