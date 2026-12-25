//! Project templates, written by the admin and read by the workstations,
//! which check their content again.

use banc_proto::template::{valid_template_name, NamedTemplate, Template, MAX_TEMPLATES};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

use crate::store::{log_event, Actor, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    BadName,
    BadSettings,
    TooMany,
}

/// Every template, by name.
pub fn all(db: &Connection) -> Result<Vec<NamedTemplate>> {
    let mut query =
        db.prepare("SELECT id, name, settings FROM project_templates ORDER BY name_key")?;
    let rows = query.query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?))
    })?;
    let mut templates = Vec::new();
    for row in rows {
        let (id, name, settings) = row?;
        templates.push(NamedTemplate {
            id,
            name,
            template: serde_json::from_str(&settings)?,
        });
    }
    Ok(templates)
}

/// The settings of a template, as they are copied into a new project.
pub(crate) fn settings(db: &Connection, id: i64) -> Result<Option<String>> {
    let query = "SELECT settings FROM project_templates WHERE id = ?1";
    Ok(db.query_row(query, [id], |row| row.get(0)).optional()?)
}

/// Adds a template, or replaces the one with this name. The projects made
/// from it keep their settings.
pub fn save(
    db: &mut Connection,
    admin: i64,
    name: &str,
    template: &Template,
    now: i64,
) -> Result<Result<(), Refused>> {
    if !valid_template_name(name) {
        return Ok(Err(Refused::BadName));
    }
    if !template.is_valid() {
        return Ok(Err(Refused::BadSettings));
    }
    let tx = db.transaction()?;
    tx.execute(
        "INSERT INTO project_templates (name, name_key, settings, updated_at)
         VALUES (?1, ?2, ?3, ?4) ON CONFLICT (name_key) DO UPDATE SET
         name = excluded.name, settings = excluded.settings, updated_at = excluded.updated_at",
        params![
            name,
            name.to_lowercase(),
            serde_json::to_string(template)?,
            now
        ],
    )?;
    let count: i64 = tx.query_row("SELECT count(*) FROM project_templates", [], |row| {
        row.get(0)
    })?;
    if count > MAX_TEMPLATES as i64 {
        // The transaction is dropped: nothing was added.
        return Ok(Err(Refused::TooMany));
    }
    let detail = json!({ "name": name, "settings": template });
    log_event(
        &tx,
        now,
        Actor::Admin(admin),
        "template_saved",
        None,
        &detail,
    )?;
    tx.commit()?;
    Ok(Ok(()))
}

/// Whether there was one to delete.
pub fn delete(db: &mut Connection, admin: i64, id: i64, now: i64) -> Result<bool> {
    let tx = db.transaction()?;
    let deleted = tx.execute("DELETE FROM project_templates WHERE id = ?1", [id])? > 0;
    if deleted {
        let detail = json!({ "template": id });
        log_event(
            &tx,
            now,
            Actor::Admin(admin),
            "template_deleted",
            None,
            &detail,
        )?;
    }
    tx.commit()?;
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use banc_proto::template::{Color, ColorManagement, FrameRate, ProxyFormat};

    use super::*;

    const HD: Template = Template {
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::F25,
        color: ColorManagement::DavinciYrgb,
        proxy: ProxyFormat::DnxhrLb,
        details: Color {
            input: None,
            timeline: None,
            output: None,
            tone_mapping: None,
            aces_output: None,
        },
        scaling: None,
    };

    #[test]
    fn a_name_is_one_template() {
        let mut db = crate::db::open_in_memory().unwrap();
        let uhd = Template {
            width: 3840,
            height: 2160,
            ..HD
        };
        save(&mut db, 1, "Pub", &HD, 0).unwrap().unwrap();
        save(&mut db, 1, "Fiction", &HD, 0).unwrap().unwrap();
        save(&mut db, 1, "PUB", &uhd, 0).unwrap().unwrap();
        let found = all(&db).unwrap();
        let names: Vec<_> = found.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Fiction", "PUB"]);
        assert_eq!(found[1].template, uhd);

        assert!(delete(&mut db, 1, found[0].id, 0).unwrap());
        assert!(!delete(&mut db, 1, found[0].id, 0).unwrap());
        assert_eq!(all(&db).unwrap().len(), 1);
    }

    #[test]
    fn bad_templates_are_refused() {
        let mut db = crate::db::open_in_memory().unwrap();
        let odd = Template { width: 1921, ..HD };
        assert_eq!(
            save(&mut db, 1, " ", &HD, 0).unwrap(),
            Err(Refused::BadName)
        );
        assert_eq!(
            save(&mut db, 1, "Pub", &odd, 0).unwrap(),
            Err(Refused::BadSettings)
        );
        for number in 0..MAX_TEMPLATES {
            save(&mut db, 1, &number.to_string(), &HD, 0)
                .unwrap()
                .unwrap();
        }
        assert_eq!(
            save(&mut db, 1, "Pub", &HD, 0).unwrap(),
            Err(Refused::TooMany)
        );
        // Replacing one stays possible.
        save(&mut db, 1, "0", &HD, 1).unwrap().unwrap();
        assert_eq!(all(&db).unwrap().len(), MAX_TEMPLATES);
    }
}
