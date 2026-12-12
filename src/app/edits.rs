//! 改方块：挖、放、火药桶炸，和网上送来的改动。
//! 谁说了算：一个人玩、主机马上改进世界、告诉大家；加入的一方请主机改，主机的决定送回来再改
//! （见 net/mod.rs"方块"）。

use glam::{IVec3, Vec3};

use crate::combat;
use crate::net::Session;
use crate::net::protocol::Edits;
use crate::sound::{self, Audio};
use crate::world::block::Block;
use crate::world::{BlockChange, World};

/// 我想改这些方块（挖、放、我这边的火药桶炸了）。我说了算（一个人玩、主机）就马上改进世界、
/// 告诉大家；加入的一方请主机改，主机改了以后从 `receive` 送回来再改（见 net/mod.rs"方块"）。
///
/// 和 `load_chunks` 一样写成只借要用的字段的自由函数，一看参数就知道它会动哪些东西。当初这样写是因为
/// 处理事件时 `renderer` 借着 `self.renderer`、不能再借整个 `self`；现在渲染器先拿出来了（见 `App::window_event`）。
pub(super) fn change_blocks(session: &Session, world: &mut World, audio: &mut Audio, edits: Edits) {
    if let Some(edits) = session.propose(edits) {
        session.share(&apply_edits(world, audio, edits));
    }
}

/// 收网络上来的消息（不等）。要改的方块（主机收到的请求、加入的一方收到的决定）马上改进世界；
/// 主机改完再告诉大家。
pub(super) fn receive(session: &mut Session, world: &mut World, audio: &mut Audio) {
    for edits in session.poll(world) {
        session.share(&apply_edits(world, audio, edits));
    }
}

/// 把 `edits` 改进世界：每一格 `set_block`（网格要重建的区块世界记着，这一帧画之前重建）。
/// 一格一格挖的、放的（`noisy`）在那一格出声、写一行日志；一下子改很多格的写一行总数。
/// 返回真的变了的格子：主机 `share` 的就是它们（本来就是这个方块的，不用告诉别人）。
fn apply_edits(world: &mut World, audio: &mut Audio, mut edits: Edits) -> Edits {
    edits.changes.retain(|change| {
        let Some(edited) = world.set_block(change.pos, change.block) else {
            return false;
        };
        if edits.noisy {
            // 挖掉的是什么方块，决定是什么声音：草、石头、木头不一样。
            if let Some(sound) = sound::edit_sound(edited.old, change.block) {
                audio.play_at(sound, block_center(change.pos));
            }
            match (change.block, edited.old) {
                (Block::Air, Some(old)) => log::info!("Dug {old:?} at {}", change.pos),
                (Block::Air, None) => log::info!("Dug an unloaded block at {}", change.pos),
                (block, _) => log::info!("Placed {block:?} at {}", change.pos),
            }
        }
        true
    });
    if !edits.noisy && !edits.changes.is_empty() {
        log::info!("Changed {} blocks at once", edits.changes.len());
    }
    edits
}

/// 火药桶在 `center` 爆炸：半径 `BLAST_RADIUS` 以内的方块变成空气（见 `World::blast`），
/// 不出挖方块的声音（"轰"是另外放的）。炸掉几格，改进世界时（`apply_edits`）记日志。
pub(super) fn blast_edits(world: &World, center: Vec3) -> Edits {
    log::info!(
        "Explosion at ({:.1}, {:.1}, {:.1})",
        center.x,
        center.y,
        center.z
    );
    Edits::quiet(
        world
            .blast(center, combat::BLAST_RADIUS)
            .into_iter()
            .map(|pos| BlockChange {
                pos,
                block: Block::Air,
            })
            .collect(),
    )
}

/// 方块 `pos` 的中心（挖、放方块的声音从这里发出来）。
fn block_center(pos: IVec3) -> Vec3 {
    pos.as_vec3() + Vec3::splat(0.5)
}
