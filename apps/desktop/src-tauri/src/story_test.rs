use engine::{Engine, SavedFile, StoryTestPreview, StoryTestPreviewRequest, StoryTestSaveRequest};
use tauri::State;

#[tauri::command]
pub async fn preview_story_test(
    engine: State<'_, Engine>,
    request: StoryTestPreviewRequest,
) -> Result<StoryTestPreview, String> {
    engine
        .preview_story_test(request)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_story_test(
    engine: State<'_, Engine>,
    request: StoryTestSaveRequest,
) -> Result<SavedFile, String> {
    engine
        .save_story_test(request)
        .await
        .map_err(|error| error.to_string())
}
