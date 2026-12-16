//! Bevy 0.20 draws every sprite through one shader that copies
//! `@builtin(instance_index)` into a `let`. On DX12, naga's HLSL backend adds
//! the draw's first instance on that copy and again at every use, so sprite
//! `n` is drawn with sprite `2n`'s transform, or not at all
//! (https://github.com/gfx-rs/wgpu/issues/4564,
//! https://github.com/bevyengine/bevy/issues/26509).
//!
//! A town is hundreds of sprites, so the view goes blank. The map keeps a
//! corner (the sprites whose doubled index still lands in the batch) and
//! flickers as batches change, and dragging the camera does not pan what is
//! on screen. WebGL does not rewrite the index, which is why the web build
//! is fine.
//!
//! `sprite_material_dx12.wesl` is Bevy 0.20.1's `sprite_material.wesl` with
//! each use reading `vertex.instance_index` directly, the same workaround
//! Bevy's mesh shaders already carry. It means the same thing on every
//! backend.

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::prelude::*;
use std::path::{Path, PathBuf};

/// Bevy's embedded path for `bevy_sprite_render`'s sprite shader.
const SHADER_PATH: &str = "bevy_sprite_render/sprite_mesh/sprite_material.wesl";

const SHADER: &str = include_str!("sprite_material_dx12.wesl");

/// Replaces Bevy's sprite shader before it is loaded.
pub struct SpriteDx12FixPlugin;

impl Plugin for SpriteDx12FixPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<EmbeddedAssetRegistry>()
            .insert_asset(PathBuf::new(), Path::new(SHADER_PATH), SHADER.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::AssetPlugin;
    use bevy::asset::AssetServer;
    use bevy::sprite_render::SpriteMeshMaterialPlugin;
    use bevy::tasks::block_on;

    /// The patched shader does not copy the instance index, which is what
    /// DX12 doubles. Bevy embeds the broken shader while its plugins build;
    /// this plugin is added afterwards and has to overwrite that exact path,
    /// or DX12 still loads the copy.
    #[test]
    fn the_fix_replaces_the_shader_bevy_embedded() {
        assert!(
            !SHADER.contains("let instance_index"),
            "a copy of instance_index is what DX12 doubles"
        );
        assert!(SHADER.contains("decompress_vertex(vertex, vertex.instance_index)"));
        assert!(SHADER.contains("get_world_from_local(vertex.instance_index)"));
        assert!(SHADER.contains("out.instance_index = vertex.instance_index"));

        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            SpriteMeshMaterialPlugin,
            SpriteDx12FixPlugin,
        ));
        let server = app.world().resource::<AssetServer>();
        let reader = server
            .get_source("embedded")
            .expect("the embedded source")
            .reader();
        let text = block_on(async {
            let mut file = reader
                .read(Path::new(SHADER_PATH))
                .await
                .expect("the sprite shader path");
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .await
                .expect("the sprite shader bytes");
            String::from_utf8(bytes).expect("the shader is text")
        });
        assert!(
            !text.contains("let instance_index"),
            "Bevy's shader is still the one that copies instance_index"
        );
        assert!(text.contains("out.instance_index = vertex.instance_index"));
    }
}
