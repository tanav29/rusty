use askama::Template;
use axum::{
    extract::{Form, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{delete, get},
    Router,
};
use serde::{Deserialize, Serialize};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tower_http::cors::CorsLayer;

// ---------------------------------------------------------------------------
// Templates
// ---------------------------------------------------------------------------

#[derive(Template)]
#[template(path = "index.html")]
struct IndexTemplate {
    title: String,
    message: String,
}

#[derive(Template)]
#[template(path = "user_list.html")]
struct UserListTemplate {
    users: Vec<User>,
}

// ---------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------

#[derive(Clone, Serialize, Deserialize)]
struct User {
    id: u32,
    name: String,
    email: String,
}

impl User {
    /// First letter of the name, used for the list avatar.
    fn initial(&self) -> String {
        self.name
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "?".to_string())
    }
}

#[derive(Deserialize)]
struct CreateUser {
    name: String,
    email: String,
}

struct AppState {
    users: Mutex<Vec<User>>,
    next_id: Mutex<u32>,
}

impl AppState {
    fn new() -> Self {
        Self {
            users: Mutex::new(Vec::new()),
            next_id: Mutex::new(1),
        }
    }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

#[tokio::main]
async fn main() {
    let state = Arc::new(AppState::new());

    let app = Router::new()
        .route("/", get(root))
        .route("/users", get(list_users).post(create_user))
        .route("/users/:id", delete(delete_user))
        .with_state(state)
        .layer(CorsLayer::permissive());

    let addr = SocketAddr::from(([127, 0, 0, 1], 3000));
    println!("Server running at http://{}", addr);

    axum::Server::bind(&addr)
        .serve(app.into_make_service())
        .await
        .unwrap();
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

async fn root() -> Html<String> {
    let template = IndexTemplate {
        title: "User directory".to_string(),
        message: "A small demo of forms and lists with Axum, Askama and htmx.".to_string(),
    };
    Html(template.render().unwrap())
}

async fn list_users(State(state): State<Arc<AppState>>) -> Html<String> {
    render_user_list(&state)
}

async fn create_user(
    State(state): State<Arc<AppState>>,
    Form(payload): Form<CreateUser>,
) -> Response {
    let name = payload.name.trim();
    let email = payload.email.trim();

    if name.is_empty() || email.is_empty() {
        let mut headers = HeaderMap::new();
        // Send this error to the form, not to the list being targeted by htmx.
        headers.insert("hx-retarget", HeaderValue::from_static("#form-errors"));
        headers.insert("hx-reswap", HeaderValue::from_static("innerHTML"));

        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            headers,
            Html(
                r#"<p class="form-error" role="alert">Name and email are both required.</p>"#
                    .to_string(),
            ),
        )
            .into_response();
    }

    {
        let mut users = state.users.lock().unwrap();
        let mut next_id = state.next_id.lock().unwrap();

        users.push(User {
            id: *next_id,
            name: name.to_string(),
            email: email.to_string(),
        });
        *next_id += 1;
    }

    // Return the full list so the empty state, count and rows all stay in sync.
    render_user_list(&state).into_response()
}

async fn delete_user(
    State(state): State<Arc<AppState>>,
    Path(id): Path<u32>,
) -> Html<String> {
    state.users.lock().unwrap().retain(|user| user.id != id);
    render_user_list(&state)
}

fn render_user_list(state: &AppState) -> Html<String> {
    let users = state.users.lock().unwrap().clone();
    Html(UserListTemplate { users }.render().unwrap())
}
