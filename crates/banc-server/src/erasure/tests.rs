use banc_proto::keys::SecretKey;
use banc_proto::project;

use super::*;
use crate::projects::tests::{key, Team, NOW};
use crate::store::active_machine;

const PAUL: u8 = 1;
const DEPOT: u8 = 3;

fn admin() -> SecretKey {
    SecretKey::from_bytes(&[77; 32])
}

impl Team {
    fn depot(&self) -> MachineRow {
        active_machine(&self.db, &key(DEPOT)).unwrap().unwrap()
    }

    /// Another project, that holds this content.
    fn other_project(&mut self, name: &str, content: &[u8]) -> i64 {
        let request = project::Request::Create {
            name: name.to_owned(),
            template: None,
            layout: Default::default(),
        };
        let project::Reply::Created { project } = self.ask(PAUL, request) else {
            panic!("project expected");
        };
        // The server draws it.
        self.db
            .execute(
                "UPDATE projects SET uid = 'drawn-' || id WHERE id = ?1",
                [project.id],
            )
            .unwrap();
        self.put(project.id, content);
        project.id
    }

    fn put(&mut self, project: i64, content: &[u8]) {
        let hash = self.announce(PAUL, content);
        let request = project::Request::Commit {
            project,
            path: "Audio/shared.wav".to_owned(),
            hash,
            base: 0,
            timeline: None,
            on_proxies: None,
            by_hand: false,
            in_resolve: false,
        };
        let reply = self.ask(PAUL, request);
        assert!(matches!(reply, project::Reply::Committed { .. }));
    }

    fn set_archived(&self, archived: bool) {
        self.db
            .execute(
                "UPDATE projects SET archived_at = ?2 WHERE id = ?1",
                params![self.project, archived.then_some(NOW)],
            )
            .unwrap();
    }

    fn order(&self) -> (SignedOrder, Order) {
        let (uid, name): (String, String) = self
            .db
            .query_row(
                "SELECT uid, name FROM projects WHERE id = ?1",
                [self.project],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let files = look(&self.db, Some(&uid)).unwrap().files;
        let order = Order::new(uid, name, &files, NOW);
        (SignedOrder::sign(&admin(), &order).unwrap(), order)
    }

    fn receive(&mut self, (signed, order): &(SignedOrder, Order)) -> Result<i64, Failed> {
        receive(&mut self.db, signed, order, NOW).unwrap()
    }

    fn known(&self, content: &[u8]) -> bool {
        self.db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM blobs WHERE hash = ?1)",
                [Hash::of(content).to_string()],
                |row| row.get(0),
            )
            .unwrap()
    }
}

/// An archived project of three contents, one of them in another project too.
fn team() -> Team {
    let mut team = Team::new();
    for (path, content) in [
        ("Audio/a.wav", &b"a"[..]),
        ("Audio/b.wav", b"b"),
        ("Audio/c.wav", b"shared"),
    ] {
        team.publish(PAUL, path, content, 0);
        team.announce(DEPOT, content);
    }
    team.other_project("Other", b"shared");
    team.set_archived(true);
    team
}

#[test]
fn only_what_nothing_else_uses_is_deleted() {
    let mut team = team();
    let found = look(&team.db, None).unwrap();
    assert_eq!(found.projects.len(), 1);
    assert_eq!((found.projects[0].files, found.projects[0].shared), (2, 1));
    let order = team.order();
    assert_eq!(order.1.files, 2);
    let project = team.receive(&order).unwrap();
    assert!(!team.known(b"a") && !team.known(b"b") && team.known(b"shared"));
    // Nothing of it can be lost any more, only what the other one uses.
    assert_eq!(
        crate::safety::look(&team.db, NOW, None)
            .unwrap()
            .total
            .files,
        1
    );
    // The same request again.
    assert_eq!(team.receive(&order), Ok(project));
    let request = project::Request::Files { project, after: 0 };
    assert_eq!(
        team.ask(PAUL, request),
        project::Reply::Refused {
            reason: project::Refusal::Erased
        }
    );
    // Its name stays taken: it is a folder on the workstations.
    let request = project::Request::Create {
        name: "film".to_owned(),
        template: None,
        layout: Default::default(),
    };
    assert!(matches!(
        team.ask(PAUL, request),
        project::Reply::Refused {
            reason: project::Refusal::NameTaken
        }
    ));
    assert_eq!(waiting(&team.db).unwrap()[&project], ["NAS"]);
}

#[test]
fn an_old_revision_or_a_version_of_another_project_keeps_a_content() {
    let mut team = team();
    // `a` becomes an old revision there, and `b` one of its versions.
    let other = team.other_project("Third", b"a");
    let hash = team.announce(PAUL, b"newer");
    let request = project::Request::Commit {
        project: other,
        path: "Audio/shared.wav".to_owned(),
        hash,
        base: 1,
        timeline: None,
        on_proxies: None,
        by_hand: false,
        in_resolve: false,
    };
    team.ask(PAUL, request);
    let request = project::Request::PublishVersion {
        project: other,
        hash: Hash::of(b"b"),
        base: None,
        comment: String::new(),
    };
    team.ask(PAUL, request);
    let order = team.order();
    assert_eq!(order.1.files, 0);
    team.receive(&order).unwrap();
    assert!(team.known(b"a") && team.known(b"b") && team.known(b"shared"));
}

/// A link of `project` to this content.
fn share(team: &Team, project: i64, content: &[u8]) {
    team.db
        .execute(
            "INSERT INTO review_links (project_id, token_hash, title, created_at, expires_at)
             VALUES (?1, randomblob(32), 'Pub', 0, 1)",
            [project],
        )
        .unwrap();
    team.db
        .execute(
            "INSERT INTO review_versions (link_id, number, blob_id, path, added_at, video, width,
               height, rate_num, rate_den, frames)
             SELECT last_insert_rowid(), 1, id, 'Exports/a.mov', 0, 'avc1.640028', 1, 1, 25, 1, 1
             FROM blobs WHERE hash = ?1",
            [Hash::of(content).to_string()],
        )
        .unwrap();
}

#[test]
fn the_links_of_an_erased_project_go_with_it() {
    let mut team = team();
    // An export replaced since, that only a link still names.
    team.announce(DEPOT, b"shown");
    share(&team, team.project, b"shown");
    let other = "SELECT id FROM projects WHERE id <> ?1";
    let other = team.db.query_row(other, [team.project], |row| row.get(0));
    share(&team, other.unwrap(), b"b");
    let order = team.order();
    // "a" and "shown". "b" is in a link of the other project.
    assert_eq!(order.1.files, 2);
    team.receive(&order).unwrap();
    assert!(!team.known(b"a") && !team.known(b"shown") && team.known(b"b"));
    let left = "SELECT count(*) FROM review_links";
    let left: i64 = team.db.query_row(left, [], |row| row.get(0)).unwrap();
    assert_eq!(left, 1);
}

#[test]
fn an_order_is_refused_if_the_project_moved() {
    let mut team = team();
    let order = team.order();
    team.set_archived(false);
    assert_eq!(team.receive(&order), Err(Failed::NotArchived));
    // Someone used one of its files elsewhere since the admin read the list.
    team.other_project("Third", b"a");
    team.set_archived(true);
    assert_eq!(team.receive(&order), Err(Failed::Changed));
    assert!(team.known(b"a") && team.known(b"b"));
}

#[test]
fn a_content_used_again_is_not_released() {
    let mut team = team();
    let order = team.order();
    let id = order.0.id();
    team.receive(&order).unwrap();
    let depot = team.depot();
    let Reply::Files { files } = files(&team.db, &id, None).unwrap() else {
        panic!("files expected");
    };
    assert!(order.1.lists(&files));
    // Before the depot is back, `a` is added to another project, and the
    // depot says that it already has it.
    team.other_project("Third", b"a");
    team.announce(DEPOT, b"a");
    team.announce(DEPOT, b"b");
    let asked: Vec<_> = [&b"a"[..], b"b", b"shared", b"unknown"]
        .into_iter()
        .map(Hash::of)
        .collect();
    let reply = release(&mut team.db, &depot, &id, &asked).unwrap();
    let expected = vec![Hash::of(b"b")];
    assert_eq!(reply, Reply::Released { files: expected });
    assert!(team.known(b"a") && team.known(b"shared") && !team.known(b"b"));
    let nothing = release(&mut team.db, &depot, &Hash::of(b"other"), &asked).unwrap();
    assert_eq!(nothing, Reply::Refused);
}

#[test]
fn each_depot_gets_an_order_once() {
    let mut team = team();
    let order = team.order();
    let project = team.receive(&order).unwrap();
    let depot = team.depot();
    let expected = Reply::Order {
        order: order.0.clone(),
    };
    assert_eq!(next(&team.db, &depot).unwrap(), expected);
    let key = admin().public();
    let orders = [order.0];
    for _ in 0..2 {
        let (reply, erased) = done(&mut team.db, &depot, &orders, Some(&key), NOW).unwrap();
        let unknown = Vec::new();
        assert_eq!((reply, erased), (Reply::Noted { unknown }, Vec::new()));
    }
    assert_eq!(next(&team.db, &depot).unwrap(), Reply::Nothing);
    assert!(!waiting(&team.db).unwrap().contains_key(&project));
}

/// The server comes back from a backup made before the order.
#[test]
fn a_restored_server_learns_the_erasure_from_the_depot() {
    let key = admin().public();
    let mut team = team();
    let order = team.order();
    let orders = [order.0.clone()];
    let depot = team.depot();
    // Signed by someone else: it means nothing.
    let forged = [SignedOrder::sign(&SecretKey::from_bytes(&[1; 32]), &order.1).unwrap()];
    let (reply, erased) = done(&mut team.db, &depot, &forged, Some(&key), NOW).unwrap();
    let unknown = vec![forged[0].id()];
    assert_eq!((reply, erased), (Reply::Noted { unknown }, Vec::new()));

    let (reply, erased) = done(&mut team.db, &depot, &orders, Some(&key), NOW).unwrap();
    let unknown = Vec::new();
    assert_eq!(reply, Reply::Noted { unknown });
    assert_eq!(erased, [team.project]);
    assert!(!team.known(b"a") && team.known(b"shared"));
    assert_eq!(next(&team.db, &depot).unwrap(), Reply::Nothing);
}

#[test]
fn a_restored_server_keeps_a_project_that_lives_on() {
    let key = admin().public();
    let mut team = team();
    let order = team.order();
    team.set_archived(false);
    team.publish(PAUL, "Audio/new.wav", b"new", 0);
    let depot = team.depot();
    let orders = [order.0];
    let (reply, erased) = done(&mut team.db, &depot, &orders, Some(&key), NOW).unwrap();
    let unknown = vec![orders[0].id()];
    assert_eq!((reply, erased), (Reply::Noted { unknown }, Vec::new()));
    assert!(team.known(b"a") && team.known(b"new"));
}
