//! Creating, updating and deleting a project's files.

use std::fs;
use std::path::{Path, PathBuf};

use super::{
    Candidate, FileKind, RootWriter, SCHEMA_HEADER, Saved, WriteError, check_unchanged,
    content_hash, is_valid_name, parse_text, slugify, write_atomic,
};
use crate::model::ProjectConfig;

impl RootWriter<'_> {
    /// A free folder name for a project called `name`: `apis`, else `apis-2`, `apis-3`…
    /// Two projects may have the same name, in different groups.
    pub fn free_project_key(&self, name: &str) -> String {
        let base = slugify(name);
        if !is_valid_name(&base) || !self.project_dir(&base).exists() {
            return base;
        }
        // Room for the number: a key has at most 64 characters, all ASCII here.
        let short = base[..base.len().min(58)].trim_end_matches('-');
        let mut number = 2;
        loop {
            let key = format!("{short}-{number}");
            if !self.project_dir(&key).exists() {
                return key;
            }
            number += 1;
        }
    }

    /// Creates `projects/<key>/` with `project.yaml` and an empty `AGENTS.md`.
    pub fn create_project(&self, key: &str, config: &ProjectConfig) -> Result<Saved, WriteError> {
        if !is_valid_name(key) {
            return Err(WriteError::InvalidName(key.to_owned()));
        }
        let dir = self.project_dir(key);
        if dir.exists() {
            return Err(WriteError::Exists(dir));
        }
        let path = self.project_file(key);
        let header = self.header(&path, FileKind::Project)?;
        let body = self.render(&path, None, config)?;
        let text = format!("{header}\n{body}");
        let saved = self.commit(Some(key), &path, &Candidate::Project(config.clone()), &text)?;
        write_atomic(&self.prompt_file(key), "")?;
        Ok(saved)
    }

    /// Replaces the content of `project.yaml` (targeted patch, see the module documentation).
    pub fn update_project(
        &self,
        key: &str,
        expected: &str,
        config: &ProjectConfig,
    ) -> Result<Saved, WriteError> {
        let path = self.project_file(key);
        let current = check_unchanged(&path, Some(expected))?
            .ok_or_else(|| WriteError::NotFound(path.clone()))?;
        let text = self.render(&path, Some(&current.text), config)?;
        self.commit(Some(key), &path, &Candidate::Project(config.clone()), &text)
    }

    /// Replaces `project.yaml` with YAML text as typed (comments kept). Validated like
    /// [`Self::update_project`]; the schema header of the file is kept when the text has none.
    pub fn update_project_text(
        &self,
        key: &str,
        expected: &str,
        text: &str,
    ) -> Result<Saved, WriteError> {
        let path = self.project_file(key);
        let current = check_unchanged(&path, Some(expected))?
            .ok_or_else(|| WriteError::NotFound(path.clone()))?;
        let config: ProjectConfig = parse_text(&path, text).map_err(|d| WriteError::Invalid {
            path: path.clone(),
            diagnostics: vec![d],
        })?;
        let old_header = current
            .text
            .lines()
            .next()
            .filter(|l| l.starts_with(SCHEMA_HEADER));
        let text = match old_header {
            Some(header) if !text.starts_with(SCHEMA_HEADER) => format!("{header}\n{text}"),
            _ => text.to_owned(),
        };
        self.commit(Some(key), &path, &Candidate::Project(config), &text)
    }

    /// Writes the project's `AGENTS.md`; `expected` = `None` when it does not exist yet.
    pub fn write_prompt(
        &self,
        key: &str,
        expected: Option<&str>,
        text: &str,
    ) -> Result<Saved, WriteError> {
        self.require_project(Some(key))?;
        let path = self.prompt_file(key);
        check_unchanged(&path, expected)?;
        write_atomic(&path, text)?;
        Ok(Saved {
            hash: content_hash(text),
            path,
            warnings: Vec::new(),
        })
    }

    /// Deletes the project's home folder (`projects/<key>/`). Refused when a repository of the
    /// project sits inside it: the user's repositories are never touched.
    pub fn delete_project_files(&self, key: &str) -> Result<PathBuf, WriteError> {
        if !is_valid_name(key) {
            return Err(WriteError::InvalidName(key.to_owned()));
        }
        let dir = self.project_dir(key);
        if !dir.is_dir() {
            return Err(WriteError::NotFound(dir));
        }
        let home = dir.canonicalize().map_err(WriteError::io(&dir))?;
        if let Some(entry) = self.catalog.projects.get(key) {
            for repo in &entry.config.value.repos {
                let path = Path::new(&repo.path);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    dir.join(path)
                };
                if path.canonicalize().is_ok_and(|p| p.starts_with(&home)) {
                    return Err(WriteError::RepoInsideHome(path));
                }
            }
        }
        fs::remove_dir_all(&dir).map_err(WriteError::io(&dir))?;
        Ok(dir)
    }
}
