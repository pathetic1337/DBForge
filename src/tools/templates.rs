//! SQL templates for "New View / Function / Procedure / Trigger / Event".

use crate::model::{Dialect, ObjKind};

pub fn new_object(d: Dialect, k: ObjKind) -> String {
    match (d, k) {
        (_, ObjKind::View) => "CREATE VIEW new_view AS\nSELECT *\nFROM table_name\nWHERE 1 = 1;\n".into(),
        (Dialect::MySql, ObjKind::Function) => "DELIMITER $$\nCREATE FUNCTION new_function(p_value INT)\nRETURNS INT\nDETERMINISTIC\nBEGIN\n  RETURN p_value * 2;\nEND$$\nDELIMITER ;\n".into(),
        (Dialect::MySql, ObjKind::Procedure) => "DELIMITER $$\nCREATE PROCEDURE new_procedure(IN p_id INT)\nBEGIN\n  SELECT * FROM table_name WHERE id = p_id;\nEND$$\nDELIMITER ;\n".into(),
        (Dialect::MySql, ObjKind::Trigger) => "DELIMITER $$\nCREATE TRIGGER trg_table_before_insert\nBEFORE INSERT ON table_name\nFOR EACH ROW\nBEGIN\n  SET NEW.created_at = NOW();\nEND$$\nDELIMITER ;\n".into(),
        (Dialect::MySql, ObjKind::Event) => "CREATE EVENT new_event\nON SCHEDULE EVERY 1 DAY\nDO\n  DELETE FROM log_table WHERE created_at < NOW() - INTERVAL 30 DAY;\n".into(),
        (Dialect::Postgres, ObjKind::Function) => "CREATE OR REPLACE FUNCTION new_function(p_value integer)\nRETURNS integer\nLANGUAGE plpgsql\nAS $$\nBEGIN\n  RETURN p_value * 2;\nEND;\n$$;\n".into(),
        (Dialect::Postgres, ObjKind::Procedure) => "CREATE OR REPLACE PROCEDURE new_procedure(p_id integer)\nLANGUAGE plpgsql\nAS $$\nBEGIN\n  UPDATE table_name SET updated_at = now() WHERE id = p_id;\nEND;\n$$;\n".into(),
        (Dialect::Postgres, ObjKind::Trigger) => "CREATE OR REPLACE FUNCTION trg_set_updated_at()\nRETURNS trigger\nLANGUAGE plpgsql\nAS $$\nBEGIN\n  NEW.updated_at := now();\n  RETURN NEW;\nEND;\n$$;\n\nCREATE TRIGGER trg_table_updated\nBEFORE UPDATE ON table_name\nFOR EACH ROW EXECUTE FUNCTION trg_set_updated_at();\n".into(),
        (Dialect::Postgres, ObjKind::Sequence) => "CREATE SEQUENCE new_sequence START 1 INCREMENT 1;\n".into(),
        (Dialect::Sqlite, ObjKind::Trigger) => "CREATE TRIGGER trg_table_after_insert\nAFTER INSERT ON table_name\nBEGIN\n  UPDATE table_name SET created_at = datetime('now') WHERE rowid = NEW.rowid;\nEND;\n".into(),
        _ => "-- not supported by this database\n".into(),
    }
}
