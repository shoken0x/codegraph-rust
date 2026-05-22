//! Framework-aware route resolver tests.
//!
//! These exercise the `frameworks` sub-module: each resolver is given
//! a synthetic DB and asserted to (a) detect its framework correctly
//! and (b) emit at least one `Route` node + `References` edge for a
//! plausible handler.

use codegraph_core::{EdgeKind, Language, Node, NodeKind};
use codegraph_db::Database;
use codegraph_resolve::frameworks::{
    detect_frameworks, ActixResolver, AspNetResolver, AxumResolver, DjangoResolver,
    ExpressResolver, FastApiResolver, FlaskResolver, FrameworkResolver, GinResolver,
    LaravelResolver, RailsResolver, ReactResolver, SpringResolver, SvelteKitResolver,
    VaporResolver, VueResolver,
};
use std::fs;
use tempfile::TempDir;

fn mk_node(id: &str, kind: NodeKind, name: &str, file: &str, lang: Language) -> Node {
    Node::new(
        id.to_string(),
        kind,
        name.to_string(),
        name.to_string(),
        file.to_string(),
        lang,
        1,
        1,
        0,
        0,
        0,
    )
}

fn open_db() -> (TempDir, Database) {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("codegraph.db");
    let db = Database::open(&path).unwrap();
    (tmp, db)
}

fn count_routes(db: &Database) -> usize {
    // FTS-by-name disjunction across every legal leading char,
    // mirroring the trick `list_import_nodes` uses internally.
    let mut terms: Vec<String> = Vec::new();
    for c in 'a'..='z' {
        terms.push(format!("name:{c}*"));
    }
    for c in '0'..='9' {
        terms.push(format!("name:{c}*"));
    }
    terms.push("name:_*".to_string());
    let q = terms.join(" OR ");
    db.search_nodes(&q, 100_000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .count()
}

#[test]
fn express_detect_returns_false_on_empty_db() {
    let (_tmp, db) = open_db();
    let r = ExpressResolver;
    assert!(!r.detect(&db));
}

#[test]
fn express_resolves_app_get_handler_to_route_node() {
    let (tmp, db) = open_db();
    // Lay source on disk so the resolver can scan it. We deliberately
    // do NOT put it under a `/tests/` segment — `is_test_path` would
    // filter that out.
    let dir = tmp.path().join("src").join("routes");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("users.ts");
    fs::write(
        &file,
        "app.get('/users', getUsers);\nrouter.post(\"/items\", createItem);\n",
    )
    .unwrap();
    let p = file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "fn1",
        NodeKind::Function,
        "getUsers",
        &p,
        Language::Typescript,
    ))
    .unwrap();

    let r = ExpressResolver;
    assert!(r.detect(&db), "express should detect on TS handler files");
    let written = r.resolve(&db).unwrap();
    assert!(
        written >= 2,
        "expected >=2 route edges (one per literal), got {written}"
    );

    let edges = db.edges_from("fn1").unwrap();
    assert!(edges.iter().any(|e| e.kind == EdgeKind::References));
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(
        routes.iter().any(|r| r.name == "GET /users"),
        "expected GET /users route, got {:?}",
        routes.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    assert!(count_routes(&db) >= 2);
}

#[test]
fn express_skips_when_source_unavailable() {
    let (_tmp, db) = open_db();
    // No real file on disk -> resolver should write zero routes
    // (no graph-only fallback per v0.3.0 spec).
    db.upsert_node(&mk_node(
        "fn-ghost",
        NodeKind::Function,
        "getUsers",
        "src/nowhere/users.ts",
        Language::Typescript,
    ))
    .unwrap();

    let r = ExpressResolver;
    assert_eq!(r.resolve(&db).unwrap(), 0);
}

#[test]
fn express_detect_rejects_handler_names_without_route_syntax() {
    // A JS/TS file with a function named `getInstance` should NOT
    // detect as Express just because the name starts with `get`. The
    // verb-prefix heuristic alone false-positives on virtually every
    // real codebase: a Rails app's React bundle has `getElement`,
    // `getState`, `postMessage` etc., and the old detector classified
    // those projects as Express — masking the real framework and
    // wasting a full source scan per "handler" file at resolve time.
    let (tmp, db) = open_db();
    let dir = tmp.path().join("src").join("utils");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("helpers.ts");
    fs::write(
        &file,
        "export function getInstance() { return new Foo(); }\n\
         export function postMessage(msg: string) {}\n",
    )
    .unwrap();
    let p = file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "util1",
        NodeKind::Function,
        "getInstance",
        &p,
        Language::Typescript,
    ))
    .unwrap();
    db.upsert_node(&mk_node(
        "util2",
        NodeKind::Function,
        "postMessage",
        &p,
        Language::Typescript,
    ))
    .unwrap();

    let r = ExpressResolver;
    assert!(
        !r.detect(&db),
        "express must not detect on verb-named utility functions without app.METHOD() syntax"
    );
}

#[test]
fn django_detect_returns_true_when_urls_py_present() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "mod1",
        NodeKind::Module,
        "urls",
        "myapp/urls.py",
        Language::Python,
    ))
    .unwrap();

    let r = DjangoResolver;
    assert!(r.detect(&db));
}

#[test]
fn django_resolves_handler_in_urls_py() {
    let (tmp, db) = open_db();
    let dir = tmp.path().join("myapp");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("urls.py");
    fs::write(
        &file,
        "from django.urls import path, re_path\n\nurlpatterns = [\n    path('users/', views.list_users),\n    re_path(r'^items/$', views.list_items),\n]\n",
    )
    .unwrap();
    let p = file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "view1",
        NodeKind::Function,
        "user_detail",
        &p,
        Language::Python,
    ))
    .unwrap();

    let r = DjangoResolver;
    let written = r.resolve(&db).unwrap();
    assert!(written >= 2, "expected >=2 route edges, got {written}");

    let edges = db.edges_from("view1").unwrap();
    assert!(edges.iter().any(|e| e.kind == EdgeKind::References));
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(
        routes.iter().any(|r| r.name.contains("users/")),
        "expected route name to contain 'users/', got {:?}",
        routes.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    assert!(count_routes(&db) >= 2);
}

#[test]
fn rails_detect_returns_true_when_routes_rb_present() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "rt",
        NodeKind::Module,
        "routes",
        "config/routes.rb",
        Language::Ruby,
    ))
    .unwrap();

    let r = RailsResolver;
    assert!(r.detect(&db));
}

#[test]
fn rails_resolves_restful_action() {
    let (tmp, db) = open_db();
    let dir = tmp.path().join("config");
    fs::create_dir_all(&dir).unwrap();
    let routes_file = dir.join("routes.rb");
    fs::write(
        &routes_file,
        "Rails.application.routes.draw do\n  get '/health' => 'system#health'\n  post '/login', to: 'sessions#create'\n  resources :users\nend\n",
    )
    .unwrap();
    let p = routes_file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "rt",
        NodeKind::Module,
        "routes",
        &p,
        Language::Ruby,
    ))
    .unwrap();

    let r = RailsResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    // 2 literal + 7 resources = 9
    assert!(written >= 9, "expected >=9 route edges, got {written}");

    let edges = db.edges_from("rt").unwrap();
    assert!(edges.iter().any(|e| e.kind == EdgeKind::References));
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(
        routes.iter().any(|r| r.name == "GET /health"),
        "expected GET /health, got {:?}",
        routes.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    assert!(routes.iter().any(|r| r.name == "GET /users"));
    assert!(routes.iter().any(|r| r.name == "GET /users/:id"));
    assert!(count_routes(&db) >= 9);
}

// ---- FastAPI ----

#[test]
fn fastapi_detects_via_import() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("main.py");
    fs::write(&file, "from fastapi import FastAPI\napp = FastAPI()\n").unwrap();
    db.upsert_node(&mk_node(
        "f1",
        NodeKind::Module,
        "main",
        file.to_str().unwrap(),
        Language::Python,
    ))
    .unwrap();

    let r = FastApiResolver;
    assert!(r.detect(&db));
}

#[test]
fn fastapi_resolves_decorated_route_from_source() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("api.py");
    fs::write(
        &file,
        "from fastapi import FastAPI\napp = FastAPI()\n\n@app.get('/users')\ndef list_users():\n    pass\n\n@app.post(\"/items\")\ndef create_item():\n    pass\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "fn-list",
        NodeKind::Function,
        "list_users",
        file.to_str().unwrap(),
        Language::Python,
    ))
    .unwrap();

    let r = FastApiResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 1, "expected >=1 route, got {written}");

    let edges = db.edges_from("fn-list").unwrap();
    assert!(edges.iter().any(|e| e.kind == EdgeKind::References));
    // Verify literal path /users was extracted.
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(routes.iter().any(|r| r.name.contains("/users")));
}

// ---- Flask ----

#[test]
fn flask_detects_via_app_route_pattern() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("app.py");
    fs::write(&file, "from flask import Flask\napp = Flask(__name__)\n").unwrap();
    db.upsert_node(&mk_node(
        "f1",
        NodeKind::Module,
        "app",
        file.to_str().unwrap(),
        Language::Python,
    ))
    .unwrap();

    let r = FlaskResolver;
    assert!(r.detect(&db));
}

#[test]
fn flask_resolves_route_with_method_list() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("flaskapp.py");
    fs::write(
        &file,
        "from flask import Flask\napp = Flask(__name__)\n\n@app.route('/login', methods=['POST'])\ndef login():\n    pass\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "fn-login",
        NodeKind::Function,
        "login",
        file.to_str().unwrap(),
        Language::Python,
    ))
    .unwrap();

    let r = FlaskResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 1);

    let routes: Vec<_> = db
        .search_nodes("name:POST*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(
        routes.iter().any(|r| r.name == "POST /login"),
        "expected POST /login route, got {:?}",
        routes.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
}

// ---- Laravel ----

#[test]
fn laravel_detects_via_routes_dir() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("routes").join("web.php");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "<?php\nRoute::get('/', function () {});\n").unwrap();
    db.upsert_node(&mk_node(
        "p1",
        NodeKind::Module,
        "web",
        file.to_str().unwrap().replace('\\', "/").as_str(),
        Language::Php,
    ))
    .unwrap();

    let r = LaravelResolver;
    assert!(r.detect(&db));
}

#[test]
fn laravel_resolves_get_route() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("routes").join("api.php");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(
        &file,
        "<?php\nRoute::get('/users', 'UserController@index');\nRoute::post('/users', 'UserController@store');\n",
    )
    .unwrap();
    let p = file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node("p1", NodeKind::Module, "api", &p, Language::Php))
        .unwrap();

    let r = LaravelResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 1, "expected >=1, got {written}");

    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(routes.iter().any(|r| r.name == "GET /users"));
}

// ---- Spring ----

#[test]
fn spring_detects_via_rest_controller() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("UserCtrl.java");
    fs::write(
        &file,
        "import org.springframework.web.bind.annotation.*;\n@RestController\npublic class UserCtrl {}\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "c1",
        NodeKind::Class,
        "UserCtrl",
        file.to_str().unwrap(),
        Language::Java,
    ))
    .unwrap();

    let r = SpringResolver;
    assert!(r.detect(&db));
}

#[test]
fn spring_resolves_get_mapping() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("UserController.java");
    fs::write(
        &file,
        "@RestController\npublic class UserController {\n  @GetMapping(\"/users\")\n  public List<User> list() { return null; }\n}\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "c1",
        NodeKind::Class,
        "UserController",
        file.to_str().unwrap(),
        Language::Java,
    ))
    .unwrap();

    let r = SpringResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 1);
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(routes.iter().any(|r| r.name == "GET /users"));
}

// ---- Gin ----

#[test]
fn gin_detects_via_gin_new() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("main.go");
    fs::write(
        &file,
        "package main\nimport \"github.com/gin-gonic/gin\"\nfunc main() { r := gin.Default(); _ = r }\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "g1",
        NodeKind::Module,
        "main",
        file.to_str().unwrap(),
        Language::Go,
    ))
    .unwrap();

    let r = GinResolver;
    assert!(r.detect(&db));
}

#[test]
fn gin_resolves_post_route() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("server.go");
    fs::write(
        &file,
        "package main\nimport \"github.com/gin-gonic/gin\"\nfunc main() {\n  r := gin.New()\n  r.POST(\"/login\", loginHandler)\n  r.GET(\"/health\", healthHandler)\n}\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "g1",
        NodeKind::Module,
        "main",
        file.to_str().unwrap(),
        Language::Go,
    ))
    .unwrap();

    let r = GinResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 1);
    let routes: Vec<_> = db
        .search_nodes("name:POST*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(routes.iter().any(|r| r.name == "POST /login"));
}

// ---- Actix ----

#[test]
fn actix_detects_via_use_actix_web() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("main.rs");
    fs::write(
        &file,
        "use actix_web::{web, App, HttpServer};\nfn main() {}\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "a1",
        NodeKind::Module,
        "main",
        file.to_str().unwrap(),
        Language::Rust,
    ))
    .unwrap();

    let r = ActixResolver;
    assert!(r.detect(&db));
}

#[test]
fn actix_resolves_route_macro() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("handlers.rs");
    fs::write(
        &file,
        "use actix_web::{get, post, web, HttpResponse};\n\n#[get(\"/users\")]\nasync fn list_users() -> HttpResponse { HttpResponse::Ok().finish() }\n\n#[post(\"/items\")]\nasync fn create_item() -> HttpResponse { HttpResponse::Ok().finish() }\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "a-mod",
        NodeKind::Module,
        "handlers",
        file.to_str().unwrap(),
        Language::Rust,
    ))
    .unwrap();

    let r = ActixResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 2, "expected >=2 routes, got {written}");
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(routes.iter().any(|r| r.name == "GET /users"));
}

// ---- Axum ----

#[test]
fn axum_detects_via_use_axum() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("main.rs");
    fs::write(&file, "use axum::{Router, routing::get};\nfn main() {}\n").unwrap();
    db.upsert_node(&mk_node(
        "x1",
        NodeKind::Module,
        "main",
        file.to_str().unwrap(),
        Language::Rust,
    ))
    .unwrap();

    let r = AxumResolver;
    assert!(r.detect(&db));
}

#[test]
fn axum_resolves_route_get() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("server.rs");
    fs::write(
        &file,
        "use axum::{Router, routing::{get, post}};\n\nfn build() -> Router {\n    Router::new()\n        .route(\"/users\", get(list_users))\n        .route(\"/items\", post(create_item))\n}\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "x-mod",
        NodeKind::Module,
        "server",
        file.to_str().unwrap(),
        Language::Rust,
    ))
    .unwrap();

    let r = AxumResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 2, "expected >=2 routes, got {written}");
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(routes.iter().any(|r| r.name == "GET /users"));
}

// ---- ASP.NET Core ----

#[test]
fn aspnet_detects_via_apicontroller_attribute() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("UserController.cs");
    fs::write(
        &file,
        "using Microsoft.AspNetCore.Mvc;\n\n[ApiController]\n[Route(\"api/users\")]\npublic class UserController : ControllerBase {}\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "n1",
        NodeKind::Class,
        "UserController",
        file.to_str().unwrap(),
        Language::Csharp,
    ))
    .unwrap();

    let r = AspNetResolver;
    assert!(r.detect(&db));
}

#[test]
fn aspnet_resolves_httpget() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("ItemsController.cs");
    fs::write(
        &file,
        "using Microsoft.AspNetCore.Mvc;\n\n[ApiController]\n[Route(\"api/items\")]\npublic class ItemsController : ControllerBase {\n    [HttpGet(\"/items\")]\n    public IActionResult List() => Ok();\n    [HttpPost]\n    public IActionResult Create() => Ok();\n}\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "n-cls",
        NodeKind::Class,
        "ItemsController",
        file.to_str().unwrap(),
        Language::Csharp,
    ))
    .unwrap();

    let r = AspNetResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 2, "expected >=2 routes, got {written}");
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(routes.iter().any(|r| r.name == "GET /items"));
}

// ---- SvelteKit ----

#[test]
fn sveltekit_detects_via_routes_dir() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "sv1",
        NodeKind::Module,
        "+page",
        "myapp/src/routes/about/+page.svelte",
        Language::Svelte,
    ))
    .unwrap();

    let r = SvelteKitResolver;
    assert!(r.detect(&db));
}

#[test]
fn sveltekit_resolves_page_route() {
    let (tmp, db) = open_db();
    // +page.svelte → GET /about
    let page = tmp.path().join("src").join("routes").join("about");
    fs::create_dir_all(&page).unwrap();
    let page_file = page.join("+page.svelte");
    fs::write(&page_file, "<h1>About</h1>\n").unwrap();
    let page_p = page_file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "sv-page",
        NodeKind::Module,
        "+page",
        &page_p,
        Language::Svelte,
    ))
    .unwrap();

    // +server.ts with GET + POST exports → /api/items
    let api = tmp
        .path()
        .join("src")
        .join("routes")
        .join("api")
        .join("items");
    fs::create_dir_all(&api).unwrap();
    let srv_file = api.join("+server.ts");
    fs::write(
        &srv_file,
        "export async function GET() { return new Response('ok'); }\nexport async function POST() { return new Response('ok'); }\n",
    )
    .unwrap();
    let srv_p = srv_file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "sv-srv",
        NodeKind::Module,
        "+server",
        &srv_p,
        Language::Typescript,
    ))
    .unwrap();

    let r = SvelteKitResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 3, "expected >=3 routes, got {written}");
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(
        routes.iter().any(|r| r.name == "GET /about"),
        "expected GET /about, got {:?}",
        routes.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    assert!(routes.iter().any(|r| r.name == "GET /api/items"));
}

// ---- Vapor ----

#[test]
fn vapor_detects_via_import_vapor() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("routes.swift");
    fs::write(
        &file,
        "import Vapor\n\nfunc routes(_ app: Application) throws {}\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "v1",
        NodeKind::Module,
        "routes",
        file.to_str().unwrap(),
        Language::Swift,
    ))
    .unwrap();

    let r = VaporResolver;
    assert!(r.detect(&db));
}

#[test]
fn vapor_resolves_get_route() {
    let (tmp, db) = open_db();
    let file = tmp.path().join("api.swift");
    fs::write(
        &file,
        "import Vapor\n\nfunc routes(_ app: Application) throws {\n    app.get(\"/users\") { req in return \"hi\" }\n    app.post(\"/items\") { req in return \"ok\" }\n}\n",
    )
    .unwrap();
    db.upsert_node(&mk_node(
        "v-mod",
        NodeKind::Module,
        "api",
        file.to_str().unwrap(),
        Language::Swift,
    ))
    .unwrap();

    let r = VaporResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 2, "expected >=2 routes, got {written}");
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(routes.iter().any(|r| r.name == "GET /users"));
}

// ---- React Router ----

#[test]
fn react_finds_route_paths() {
    let (tmp, db) = open_db();
    let dir = tmp.path().join("src");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("App.tsx");
    fs::write(
        &file,
        "import { Routes, Route } from 'react-router-dom';\n\nexport function App() {\n  return (\n    <Routes>\n      <Route path=\"/users\" element={<UserList />} />\n      <Route path='/items/:id' element={<ItemDetail />} />\n    </Routes>\n  );\n}\n",
    )
    .unwrap();
    let p = file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "rt-mod",
        NodeKind::Module,
        "App",
        &p,
        Language::Tsx,
    ))
    .unwrap();

    let r = ReactResolver;
    assert!(r.detect(&db), "react should detect via react-router import");
    let written = r.resolve(&db).unwrap();
    assert!(written >= 2, "expected >=2 routes, got {written}");

    let edges = db.edges_from("rt-mod").unwrap();
    assert!(edges.iter().any(|e| e.kind == EdgeKind::References));
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(
        routes.iter().any(|r| r.name == "GET /users"),
        "expected GET /users, got {:?}",
        routes.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    assert!(routes.iter().any(|r| r.name == "GET /items/:id"));
}

#[test]
fn react_finds_object_literal_routes() {
    let (tmp, db) = open_db();
    let dir = tmp.path().join("src");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("router.tsx");
    fs::write(
        &file,
        "import { createBrowserRouter } from 'react-router-dom';\n\nexport const router = createBrowserRouter([\n  { path: '/dashboard', element: <Dashboard /> },\n  { path: '/profile', element: <Profile /> },\n]);\n",
    )
    .unwrap();
    let p = file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "rt-obj",
        NodeKind::Module,
        "router",
        &p,
        Language::Tsx,
    ))
    .unwrap();

    let r = ReactResolver;
    assert!(r.detect(&db));
    let written = r.resolve(&db).unwrap();
    assert!(written >= 2, "expected >=2 routes, got {written}");

    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(routes.iter().any(|r| r.name == "GET /dashboard"));
    assert!(routes.iter().any(|r| r.name == "GET /profile"));
}

#[test]
fn react_skips_when_source_unavailable() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "rt-ghost",
        NodeKind::Module,
        "App",
        "src/missing/App.tsx",
        Language::Tsx,
    ))
    .unwrap();

    let r = ReactResolver;
    assert_eq!(r.resolve(&db).unwrap(), 0);
}

// ---- Vue Router ----

#[test]
fn vue_finds_route_paths() {
    let (tmp, db) = open_db();
    let dir = tmp.path().join("src");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("router.ts");
    fs::write(
        &file,
        "import { createRouter, createWebHistory } from 'vue-router';\nimport UserList from './UserList.vue';\nimport About from './About.vue';\n\nconst routes = [\n  { path: '/users', component: UserList },\n  { path: '/about', component: About },\n];\n\nexport default createRouter({ history: createWebHistory(), routes });\n",
    )
    .unwrap();
    let p = file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "vu-mod",
        NodeKind::Module,
        "router",
        &p,
        Language::Typescript,
    ))
    .unwrap();

    let r = VueResolver;
    assert!(r.detect(&db), "vue should detect via vue-router import");
    let written = r.resolve(&db).unwrap();
    assert!(written >= 2, "expected >=2 routes, got {written}");

    let edges = db.edges_from("vu-mod").unwrap();
    assert!(edges.iter().any(|e| e.kind == EdgeKind::References));
    let routes: Vec<_> = db
        .search_nodes("name:GET*", 1000)
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NodeKind::Route)
        .collect();
    assert!(
        routes.iter().any(|r| r.name == "GET /users"),
        "expected GET /users, got {:?}",
        routes.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    assert!(routes.iter().any(|r| r.name == "GET /about"));
}

#[test]
fn vue_detects_via_dot_vue_file() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "v1",
        NodeKind::Component,
        "App",
        "src/App.vue",
        Language::Vue,
    ))
    .unwrap();

    let r = VueResolver;
    assert!(r.detect(&db));
}

#[test]
fn vue_skips_when_source_unavailable() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "vu-ghost",
        NodeKind::Module,
        "router",
        "src/missing/router.ts",
        Language::Typescript,
    ))
    .unwrap();

    let r = VueResolver;
    assert_eq!(r.resolve(&db).unwrap(), 0);
}

// v0.4.0 G: resolvers can share one pre-fetched node snapshot instead
// of each calling `list_all_nodes` (a wide FTS5 prefix-disjunction
// scan) themselves. The cached-path output must match what running
// `resolve(&db)` per-resolver produces.
#[test]
fn resolve_with_nodes_shares_node_snapshot_across_resolvers() {
    use codegraph_resolve::frameworks::list_all_nodes;

    let (tmp, db) = open_db();

    // Express handler: app.get('/users', ...).
    let ex_dir = tmp.path().join("src").join("routes");
    fs::create_dir_all(&ex_dir).unwrap();
    let ex_file = ex_dir.join("users.ts");
    fs::write(&ex_file, "app.get('/users', getUsers);\n").unwrap();
    let ex_path = ex_file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "ex-fn",
        NodeKind::Function,
        "getUsers",
        &ex_path,
        Language::Typescript,
    ))
    .unwrap();

    // React Router router module.
    let rc_dir = tmp.path().join("src2");
    fs::create_dir_all(&rc_dir).unwrap();
    let rc_file = rc_dir.join("router.tsx");
    fs::write(
        &rc_file,
        "import { createBrowserRouter } from 'react-router-dom';\nconst router = createBrowserRouter([\n  { path: '/dashboard', element: <Dash /> },\n]);\n",
    )
    .unwrap();
    let rc_path = rc_file.to_str().unwrap().replace('\\', "/");
    db.upsert_node(&mk_node(
        "rc-mod",
        NodeKind::Module,
        "router",
        &rc_path,
        Language::Tsx,
    ))
    .unwrap();

    // Pre-fetch once — what cmd_index / cmd_resolve / tool_resolve do.
    let all_nodes = list_all_nodes(&db).unwrap();
    assert!(!all_nodes.is_empty());

    let express = ExpressResolver;
    let react = ReactResolver;
    let ex_written = express.resolve_with_nodes(&db, &all_nodes).unwrap();
    let rc_written = react.resolve_with_nodes(&db, &all_nodes).unwrap();

    assert!(
        ex_written >= 1,
        "expected >=1 express route, got {ex_written}"
    );
    assert!(
        rc_written >= 1,
        "expected >=1 react route, got {rc_written}"
    );

    // Edges must land on the same handler nodes as the legacy
    // per-resolver path would have produced.
    let ex_edges = db.edges_from("ex-fn").unwrap();
    assert!(ex_edges.iter().any(|e| e.kind == EdgeKind::References));
    let rc_edges = db.edges_from("rc-mod").unwrap();
    assert!(rc_edges.iter().any(|e| e.kind == EdgeKind::References));

    // Re-running with the same cache must be idempotent.
    assert_eq!(express.resolve_with_nodes(&db, &all_nodes).unwrap(), 0);
    assert_eq!(react.resolve_with_nodes(&db, &all_nodes).unwrap(), 0);
}

#[test]
fn detect_frameworks_returns_only_active_ones() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "rt",
        NodeKind::Module,
        "routes",
        "config/routes.rb",
        Language::Ruby,
    ))
    .unwrap();

    let active = detect_frameworks(&db);
    let names: Vec<&str> = active.iter().map(|r| r.name()).collect();
    assert!(names.contains(&"rails"));
    assert!(!names.contains(&"express"));
    assert!(!names.contains(&"django"));
}
