//! 方块类型，以及每种方块的每个面用哪张贴图。
//!
//! 这里只描述"世界里有什么"，不碰 wgpu：贴图层只是一个编号（`TextureLayer`），
//! 由渲染器按这个编号生成贴图、放进纹理数组。

use glam::IVec3;

/// 一格里放的是什么方块。
///
/// `#[repr(u8)]` 让每个方块只占 1 个字节，一个区块 16 × 128 × 16 格正好 32 KB。
/// 新的方块类型按 spec 的顺序加在后面，已有方块的编号保持不变。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Air = 0,
    Grass,
    Dirt,
    Stone,
}

impl Block {
    /// 透明的方块挡不住视线，所以紧挨着它的面要画出来（见 `mesher.rs` 的面剔除）。
    pub fn is_transparent(self) -> bool {
        self == Block::Air
    }

    /// 这个方块的 `face` 面用纹理数组里的哪一层贴图。
    pub fn face_texture(self, face: Face) -> TextureLayer {
        match self {
            Block::Grass => match face {
                Face::PosY => TextureLayer::GrassTop,
                Face::NegY => TextureLayer::Dirt,
                _ => TextureLayer::GrassSide,
            },
            Block::Dirt => TextureLayer::Dirt,
            Block::Stone => TextureLayer::Stone,
            Block::Air => unreachable!("air has no faces"),
        }
    }
}

/// 方块的 6 个面，用朝外的坐标轴方向命名。
#[derive(Clone, Copy, Debug)]
pub enum Face {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl Face {
    pub const ALL: [Face; 6] = [
        Face::PosX,
        Face::NegX,
        Face::PosY,
        Face::NegY,
        Face::PosZ,
        Face::NegZ,
    ];

    /// 面的法线：垂直于这个面、指向方块外面的方向。
    /// 方块坐标加上它，就是这个面挨着的那一格。
    pub fn normal(self) -> IVec3 {
        match self {
            Face::PosX => IVec3::X,
            Face::NegX => IVec3::NEG_X,
            Face::PosY => IVec3::Y,
            Face::NegY => IVec3::NEG_Y,
            Face::PosZ => IVec3::Z,
            Face::NegZ => IVec3::NEG_Z,
        }
    }
}

/// 纹理数组里的每一层贴图。枚举值就是层号。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureLayer {
    GrassTop = 0,
    GrassSide = 1,
    Dirt = 2,
    Stone = 3,
}

impl TextureLayer {
    /// 所有贴图层，按层号排列。
    pub const ALL: [TextureLayer; 4] = [
        TextureLayer::GrassTop,
        TextureLayer::GrassSide,
        TextureLayer::Dirt,
        TextureLayer::Stone,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_air_is_transparent() {
        assert!(Block::Air.is_transparent());
        for block in [Block::Grass, Block::Dirt, Block::Stone] {
            assert!(!block.is_transparent(), "{block:?}");
        }
    }

    #[test]
    fn grass_has_grass_on_top_dirt_below_and_grass_side_around() {
        assert_eq!(
            Block::Grass.face_texture(Face::PosY),
            TextureLayer::GrassTop
        );
        assert_eq!(Block::Grass.face_texture(Face::NegY), TextureLayer::Dirt);
        for face in [Face::PosX, Face::NegX, Face::PosZ, Face::NegZ] {
            assert_eq!(
                Block::Grass.face_texture(face),
                TextureLayer::GrassSide,
                "{face:?}"
            );
        }
    }

    #[test]
    fn dirt_and_stone_look_the_same_on_every_face() {
        for face in Face::ALL {
            assert_eq!(
                Block::Dirt.face_texture(face),
                TextureLayer::Dirt,
                "{face:?}"
            );
            assert_eq!(
                Block::Stone.face_texture(face),
                TextureLayer::Stone,
                "{face:?}"
            );
        }
    }

    #[test]
    fn face_normals_point_out_along_their_axis() {
        let expected = [
            (Face::PosX, IVec3::X),
            (Face::NegX, IVec3::NEG_X),
            (Face::PosY, IVec3::Y),
            (Face::NegY, IVec3::NEG_Y),
            (Face::PosZ, IVec3::Z),
            (Face::NegZ, IVec3::NEG_Z),
        ];
        for (face, normal) in expected {
            assert_eq!(face.normal(), normal, "{face:?}");
        }
    }
}
