//! The app's tab in the kanban's tasks (see `brxsys-task-view-api`). Its page is the frontend's
//! `TaskViewPage.tsx`. The list isn't secret: anyone may read it.

use axum::{Json, Router, routing::get};
use brxsys_task_view_api::{TaskView, VIEWS_PATH};

pub fn router() -> Router {
    Router::new().route(VIEWS_PATH, get(list))
}

async fn list() -> Json<Vec<TaskView>> {
    Json(vec![TaskView {
        name: "demo".into(),
        title: "Demo".into(),
        icon: "star".into(),
        path: "/task".into(),
        needs: vec!["demo".into()],
        wide: false,
    }])
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn lists_views_the_kanban_takes() {
        let axum::Json(views) = super::list().await;
        for view in views {
            assert_eq!(view.problem(), None, "{}", view.name);
        }
    }
}
