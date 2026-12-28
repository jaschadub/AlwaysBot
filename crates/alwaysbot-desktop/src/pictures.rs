//! Pictures in the chat and on the Info Sheet: loads one for the page to
//! draw, and opens it in the user's image viewer on a click. The rules are
//! in `alwaysbot_core::pictures`.

use alwaysbot_brain::pictures::{load, Loaded};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::{character, pictures, Config};
use serde::Serialize;

/// What the page draws.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Picture {
    /// The picture as a `data:` address.
    Shown { data: String },
    /// A button that names the site first.
    Ask { site: String },
}

/// Loads the picture at `source`; `agreed` once the user clicked to.
#[tauri::command]
pub async fn picture(source: String, agreed: bool) -> Result<Picture, String> {
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    let config = Config::load(&paths.config()).unwrap_or_default().pictures;
    match load(&paths.home, &config, &source, agreed).await? {
        Loaded::Ask(site) => Ok(Picture::Ask { site }),
        Loaded::Kept(path) => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let (_, kind) = pictures::kind(&bytes).ok_or("that is not a picture")?;
            Ok(Picture::Shown {
                data: format!("data:{kind};base64,{}", character::base64(&bytes)),
            })
        }
    }
}

/// Opens a picture that is shown in the default image viewer. It opens
/// AlwaysBot's own copy, whose name says what kind of picture it is, so
/// nothing else can start.
#[tauri::command]
pub fn open_picture(source: String) -> Result<(), String> {
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    let copy = pictures::kept(&paths.home, &pictures::source(&source)?)
        .ok_or("The picture is gone; ask for it again.")?;
    crate::sheet::hand_to_opener(&copy.display().to_string())
        .map_err(|e| format!("Could not open the picture: {e}"))
}
