//! The tab of the kanban's tasks that have a merge request (see `brxsys-task-view-api`): the address
//! in their `mr` metadata. The list isn't secret: anyone may read it.

use axum::{Json, Router, routing::get};
use brxsys_task_view_api::{TaskView, VIEWS_PATH};

pub fn router() -> Router {
    Router::new().route(VIEWS_PATH, get(list))
}

async fn list() -> Json<Vec<TaskView>> {
    Json(vec![TaskView {
        name: "review".into(),
        title: "Changes".into(),
        icon: "git-pull-request".into(),
        path: "/task".into(),
        needs: vec!["mr".into()],
        wide: true,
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
