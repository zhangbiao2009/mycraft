//! 方块类型，以及每种方块的每个面用哪张贴图。
//!
//! 这里只描述"世界里有什么"，不碰 wgpu：贴图层只是一个编号（`TextureLayer`），
//! 由渲染器按这个编号生成贴图、放进纹理数组。

use glam::IVec3;
use serde::{Deserialize, Serialize};

/// 一格里放的是什么方块。
///
/// `#[repr(u8)]` 让每个方块只占 1 个字节，一个区块 16 × 128 × 16 格正好 32 KB。
/// 新的方块类型按 spec 的顺序加在后面，已有方块的编号保持不变。
///
/// 联机时方块也要发给别人（见 net/protocol.rs），所以能编码（`Serialize`、`Deserialize`）：
/// postcard 按变体的顺序编号，网络上就是这个号。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Block {
    Air = 0,
    Grass,
    Dirt,
    Stone,
    Sand,
    Wood,
    Leaves,
    Planks,
    /// 硬石（M12a）：挖不动、炸不掉，不在快捷栏里，只给地图用（竞技场的墙、刷怪点的柱子）。
    /// "改不了"这条规则见 `is_changeable`。
    Hardstone,
}

impl Block {
    /// 快捷栏：数字键 1–7 依次选这些方块。除了空气和硬石（M12a，只给地图用）以外的所有方块，按编号排列。
    pub const HOTBAR: [Block; 7] = [
        Block::Grass,
        Block::Dirt,
        Block::Stone,
        Block::Sand,
        Block::Wood,
        Block::Leaves,
        Block::Planks,
    ];

    /// 能不能改：挖掉、炸掉、换成别的方块。只有硬石不能（M12a）。
    ///
    /// 世界里改方块的地方都看它（`World::set_block`、区块生成时补改动），
    /// 这样别人发来的、存档里读出来的改动也碰不了硬石，不用在挖、炸、联机各写一遍。
    pub fn is_changeable(self) -> bool {
        self != Block::Hardstone
    }

    /// 透明的方块挡不住视线，所以紧挨着它的面要画出来（见 `mesher.rs` 的面剔除）。
    ///
    /// 树叶虽然是实心方块，但贴图上有镂空，透过它能看到后面的东西，所以也算透明：
    /// 挨着树叶的面不能剔除，否则透过树叶的洞会看到"空心"的方块。
    pub fn is_transparent(self) -> bool {
        matches!(self, Block::Air | Block::Leaves)
    }

    /// 天然的地面：草、土、沙、石。怪物只出生在它上面（不出在树上、玩家盖的木板上）。
    pub fn is_natural_ground(self) -> bool {
        matches!(
            self,
            Block::Grass | Block::Dirt | Block::Sand | Block::Stone
        )
    }

    /// 树：树叶和树干。玩家不出生在树顶上（见 `player::home_column`）。
    pub fn is_tree(self) -> bool {
        matches!(self, Block::Leaves | Block::Wood)
    }

    /// 实心的方块会挡住人、能站在上面，也能被准星选中。除了空气都是实心的。
    ///
    /// 和"透明"是两回事：树叶透明（挨着它的面要画），但它是实心的。
    pub fn is_solid(self) -> bool {
        self != Block::Air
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
            Block::Sand => TextureLayer::Sand,
            // 木头：上下两面是年轮，四周是树皮。
            Block::Wood => match face {
                Face::PosY | Face::NegY => TextureLayer::WoodTop,
                _ => TextureLayer::WoodSide,
            },
            Block::Leaves => TextureLayer::Leaves,
            Block::Planks => TextureLayer::Planks,
            Block::Hardstone => TextureLayer::Hardstone,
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
    Sand = 4,
    /// 树皮，木头的四个侧面。
    WoodSide = 5,
    /// 年轮，木头的上下两面。
    WoodTop = 6,
    /// 树叶，有镂空（alpha 为 0 的像素）。
    Leaves = 7,
    /// 木板，横向的木纹。
    Planks = 8,
    /// 硬石（M12a）：深蓝灰色，带浅色斑点。
    Hardstone = 9,
}

impl TextureLayer {
    /// 所有贴图层，按层号排列。
    pub const ALL: [TextureLayer; 10] = [
        TextureLayer::GrassTop,
        TextureLayer::GrassSide,
        TextureLayer::Dirt,
        TextureLayer::Stone,
        TextureLayer::Sand,
        TextureLayer::WoodSide,
        TextureLayer::WoodTop,
        TextureLayer::Leaves,
        TextureLayer::Planks,
        TextureLayer::Hardstone,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 树叶透明但是实心（能站在上面、会挡住人），空气既透明又不实心。
    #[test]
    fn everything_except_air_is_solid_even_transparent_leaves() {
        assert!(!Block::Air.is_solid());
        assert!(Block::HOTBAR.iter().all(|block| block.is_solid()));
        assert!(Block::Leaves.is_solid() && Block::Leaves.is_transparent());
    }

    /// 硬石（M12a）：实心、不透明、不在快捷栏里，每个面都是硬石的贴图；只有它改不了。
    #[test]
    fn hardstone_is_solid_opaque_and_not_in_the_hotbar() {
        assert!(Block::Hardstone.is_solid());
        assert!(!Block::Hardstone.is_transparent());
        assert!(!Block::HOTBAR.contains(&Block::Hardstone));
        for face in Face::ALL {
            assert_eq!(
                Block::Hardstone.face_texture(face),
                TextureLayer::Hardstone,
                "{face:?}"
            );
        }
        assert!(!Block::Hardstone.is_changeable());
        assert!(Block::Air.is_changeable());
        assert!(Block::HOTBAR.iter().all(|block| block.is_changeable()));
    }

    /// 天然的地面（怪物出生、找出生点时能站的）只有草、土、沙、石；树只有树叶和木头。
    /// 木板、硬石是人或地图放的，不算天然的地面。
    #[test]
    fn natural_ground_and_trees() {
        use Block::*;
        let every = [
            Air, Grass, Dirt, Stone, Sand, Wood, Leaves, Planks, Hardstone,
        ];
        let ground: Vec<_> = every
            .into_iter()
            .filter(|b| b.is_natural_ground())
            .collect();
        assert_eq!(ground, [Grass, Dirt, Stone, Sand]);
        let trees: Vec<_> = every.into_iter().filter(|b| b.is_tree()).collect();
        assert_eq!(trees, [Wood, Leaves]);
    }

    #[test]
    fn only_air_and_leaves_are_transparent() {
        assert!(Block::Air.is_transparent());
        assert!(Block::Leaves.is_transparent());
        for block in [
            Block::Grass,
            Block::Dirt,
            Block::Stone,
            Block::Sand,
            Block::Wood,
            Block::Planks,
        ] {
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
    fn single_texture_blocks_look_the_same_on_every_face() {
        let blocks = [
            (Block::Dirt, TextureLayer::Dirt),
            (Block::Stone, TextureLayer::Stone),
            (Block::Sand, TextureLayer::Sand),
            (Block::Leaves, TextureLayer::Leaves),
            (Block::Planks, TextureLayer::Planks),
        ];
        for (block, layer) in blocks {
            for face in Face::ALL {
                assert_eq!(block.face_texture(face), layer, "{block:?} {face:?}");
            }
        }
    }

    #[test]
    fn wood_has_rings_on_top_and_bottom_and_bark_around() {
        assert_eq!(Block::Wood.face_texture(Face::PosY), TextureLayer::WoodTop);
        assert_eq!(Block::Wood.face_texture(Face::NegY), TextureLayer::WoodTop);
        for face in [Face::PosX, Face::NegX, Face::PosZ, Face::NegZ] {
            assert_eq!(
                Block::Wood.face_texture(face),
                TextureLayer::WoodSide,
                "{face:?}"
            );
        }
    }

    #[test]
    fn block_ids_follow_the_spec_order() {
        let ids = [
            Block::Air,
            Block::Grass,
            Block::Dirt,
            Block::Stone,
            Block::Sand,
            Block::Wood,
            Block::Leaves,
            Block::Planks,
        ]
        .map(|b| b as u8);
        assert_eq!(ids, [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn the_hotbar_holds_every_block_except_air_in_id_order() {
        assert_eq!(Block::HOTBAR.map(|b| b as u8), [1, 2, 3, 4, 5, 6, 7]);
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
