//! End-to-end Calls-edge resolution for Ruby.

use codegraph_db::Database;
use codegraph_extract::{extract_source, ExtractInput};
use codegraph_graph::GraphQuery;
use codegraph_resolve::resolve_calls;
use tempfile::TempDir;

fn open_db() -> (TempDir, Database) {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(tmp.path().join("codegraph.db")).unwrap();
    (tmp, db)
}

fn index_ruby(db: &Database, path: &str, src: &str) {
    let result = extract_source(ExtractInput {
        path,
        source: src,
        language: codegraph_core::Language::Ruby,
    })
    .unwrap();
    for n in &result.nodes {
        db.upsert_node(n).unwrap();
    }
    for cs in &result.call_sites {
        db.upsert_call_site(
            &cs.enclosing_id,
            &cs.name,
            &cs.file_path,
            "ruby",
            cs.start_line,
            cs.start_column,
        )
        .unwrap();
    }
}

#[test]
fn ruby_method_call_resolves_within_class() {
    let (_tmp, db) = open_db();
    let src = r#"
class T
  def helper
  end
  def drive
    self.helper
  end
end
"#;
    index_ruby(&db, "lib/t.rb", src);
    resolve_calls(&db).unwrap();

    let drive = codegraph_extract::node_id("lib/t.rb", "lib/t.rb::T::drive");
    let helper = codegraph_extract::node_id("lib/t.rb", "lib/t.rb::T::helper");
    let q = GraphQuery::new(&db);
    assert!(
        q.callees(&drive).unwrap().contains(&helper),
        "drive should call helper; got {:?}",
        q.callees(&drive).unwrap()
    );
}

/// Rails ActiveRecord idiom: a controller's `index` action calls
/// `ReservationRequest.all` (or `find_by`, `where`, `create!`, …).
/// `find_by` is metaprogrammed by ActiveRecord — there's no
/// `find_by` Function/Method to resolve to — so without the
/// receiver-as-callsite extension `codegraph_callers("ReservationRequest")`
/// returns "no callers". The extractor now emits an additional
/// call site for the constant receiver, and the resolver falls
/// back to Class/Module when no Function/Method matches, so the
/// edge controller#index → ReservationRequest is written.
#[test]
fn ruby_constant_receiver_resolves_to_class_caller() {
    let (_tmp, db) = open_db();
    let model_src = r#"
class ReservationRequest
end
"#;
    let controller_src = r#"
class ReservationsController
  def index
    ReservationRequest.find_by(id: 1)
  end
end
"#;
    index_ruby(&db, "app/models/reservation_request.rb", model_src);
    index_ruby(
        &db,
        "app/controllers/reservations_controller.rb",
        controller_src,
    );
    resolve_calls(&db).unwrap();

    let model = codegraph_extract::node_id(
        "app/models/reservation_request.rb",
        "app/models/reservation_request.rb::ReservationRequest",
    );
    let index = codegraph_extract::node_id(
        "app/controllers/reservations_controller.rb",
        "app/controllers/reservations_controller.rb::ReservationsController::index",
    );

    let q = GraphQuery::new(&db);
    let callers = q.callers(&model).unwrap();
    assert!(
        callers.contains(&index),
        "ReservationRequest should have ReservationsController#index as a caller; got {callers:?}"
    );
}
