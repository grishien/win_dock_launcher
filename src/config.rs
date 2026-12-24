use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub path: String,
    #[serde(default)]
    pub args: String,
}

pub fn config_path() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA")
        .ok_or_else(|| "Не задана переменная окружения APPDATA".to_string())?;
    Ok(PathBuf::from(appdata).join("slidedock").join("config.json"))
}

pub fn load(path: &Path) -> Result<Vec<Item>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(format!(
                "Не удалось прочитать конфиг {}: {error}",
                path.display()
            ))
        }
    };

    serde_json::from_str(&text)
        .map_err(|error| format!("Конфиг {} содержит некорректный JSON: {error}", path.display()))
}

pub fn save(path: &Path, items: &[Item]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|error| format!("Не удалось создать папку {}: {error}", dir.display()))?;
    }

    let json = serde_json::to_string_pretty(items)
        .map_err(|error| format!("Не удалось сериализовать конфиг: {error}"))?;

    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)
        .map_err(|error| format!("Не удалось записать {}: {error}", tmp.display()))?;
    fs::rename(&tmp, path)
        .map_err(|error| format!("Не удалось заменить {}: {error}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "slidedock_test_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn config_round_trip() {
        let dir = temp_dir();
        let path = dir.join("config.json");

        assert_eq!(load(&path).unwrap(), Vec::<Item>::new());

        let items = vec![
            Item {
                path: r"C:\Tools\app.exe".to_string(),
                args: "--flag".to_string(),
            },
            Item {
                path: r"C:\Scripts\run.ps1".to_string(),
                args: String::new(),
            },
        ];
        save(&path, &items).unwrap();
        assert_eq!(load(&path).unwrap(), items);

        fs::write(&path, r#"[{"path":"C:\\x.bat"}]"#).unwrap();
        assert_eq!(
            load(&path).unwrap(),
            vec![Item {
                path: r"C:\x.bat".to_string(),
                args: String::new(),
            }]
        );

        fs::write(&path, "{not json").unwrap();
        assert!(load(&path).is_err());

        fs::remove_dir_all(&dir).unwrap();
    }
}
