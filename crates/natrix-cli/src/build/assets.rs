//! Assets bundling and optimization

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use super::{MACRO_OUTPUT_DIR, options, utils};
use crate::prelude::*;

/// Describes the translation from asset paths to wanted url
#[derive(Default)]
pub struct AssetManifest {
    /// A mapping from runtime url to source path
    pub mapping: HashMap<String, PathBuf>,
}

/// Collect the outputs of the macros
pub fn collect_macro_output(config: &options::BuildConfig) -> Result<AssetManifest> {
    let mut asset_files = Vec::new();

    for file in get_macro_output_files(config)? {
        asset_files.push(file);
    }

    let manifest = collect_asset_manifest(asset_files)?;

    if !config.should_direct_serve_files() {
        copy_assets_to_dist(config, &manifest)?;
    }

    Ok(manifest)
}

/// Copy asset manifest to dist folder
pub fn copy_assets_to_dist(config: &options::BuildConfig, manifest: &AssetManifest) -> Result<()> {
    let spinner = utils::create_spinner("📂 Copying Assets")?;

    let entries: Vec<(&PathBuf, PathBuf)> = manifest
        .mapping
        .iter()
        .map(|(wanted_url, file)| (file, config.dist.join(wanted_url)))
        .collect();

    let thread_count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(entries.len().max(1));
    let chunk_size = entries.len().div_ceil(thread_count).max(1);

    let result: Result<()> = std::thread::scope(|scope| {
        let handles: Vec<_> = entries
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    for (file, target_file) in chunk {
                        fs::copy(file, target_file)?;
                    }
                    Ok::<(), std::io::Error>(())
                })
            })
            .collect();

        for handle in handles {
            handle
                .join()
                .map_err(|_| anyhow!("Asset copy thread panicked"))??;
        }
        Ok(())
    });

    spinner.finish();
    result
}

/// Collect the `.asset` files into a asset manifest
pub fn collect_asset_manifest(asset_files: Vec<PathBuf>) -> Result<AssetManifest> {
    let spinner = utils::create_spinner("📋 Parsing Asset Manifest")?;

    let mut mapping = HashMap::with_capacity(asset_files.len());
    for file in asset_files {
        let mut file_reader = fs::File::open(file)?;
        let natrix_shared::macros::MacroEmission::Asset { path, emitted_path } =
            natrix_shared::macros::serde_json::from_reader(&mut file_reader)?;
        mapping.insert(emitted_path, path);
    }

    spinner.finish();
    Ok(AssetManifest { mapping })
}

/// Get all files in the sub folders of `MACRO_OUTPUT_DIR`
pub fn get_macro_output_files(
    config: &options::BuildConfig,
) -> Result<impl Iterator<Item = PathBuf>> {
    Ok(fs::read_dir(config.temp_dir.join(MACRO_OUTPUT_DIR))?
        .flatten()
        .flat_map(|folder| fs::read_dir(folder.path()).into_iter().flatten().flatten())
        .map(|entry| entry.path()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_assets_to_dist_copies_all_files() {
        let base = std::env::temp_dir().join(format!("natrix-asset-test-{}", std::process::id()));
        let src = base.join("src");
        let dist = base.join("dist");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dist).unwrap();

        let mut mapping = HashMap::new();
        for i in 0..50 {
            let path = src.join(format!("file{i}.txt"));
            fs::write(&path, format!("content {i}")).unwrap();
            mapping.insert(format!("file{i}.txt"), path);
        }

        let config = options::BuildConfig {
            profile: options::BuildProfile::Dev,
            dist: dist.clone(),
            temp_dir: base.join("temp"),
            live_reload: None,
            cache_bust: options::CacheBustOption::None,
            base_path: "/".into(),
            invalidate_cache: false,
            ssg: false,
        };
        copy_assets_to_dist(&config, &AssetManifest { mapping }).unwrap();

        for i in 0..50 {
            let copied = fs::read_to_string(dist.join(format!("file{i}.txt"))).unwrap();
            assert_eq!(copied, format!("content {i}"));
        }
        let _ = fs::remove_dir_all(&base);
    }
}
