use super::*;

fn row_tiles() -> Vec<TileHit> {
    // 6-column standard tiles: width 117.66, gap 4, height 106
    let w = 117.66;
    (0..3)
        .map(|slot| TileHit {
            slot,
            is_folder: slot == 2,
            rect: Rect::new(slot as f32 * (w + COLUMN_GAP), 0.0, w, 106.0),
        })
        .collect()
}

#[test]
fn centre_of_app_groups_immediately_and_covers_at_least_half_width() {
    let tiles = row_tiles();
    let target = tiles[1];
    // Centre covers at least 50% of tile width (56%)
    let left_quarter = target.rect.x + target.rect.width * 0.26;
    let middle = target.rect.x + target.rect.width * 0.50;
    let right_quarter = target.rect.x + target.rect.width * 0.74;
    for x in [left_quarter, middle, right_quarter] {
        assert_eq!(
            hit_board(&tiles, x, 50.0, Some(0), false),
            DropTarget::GroupWith { slot: 1 }
        );
    }
}

#[test]
fn centre_of_folder_adds_to_folder_immediately() {
    let tiles = row_tiles();
    let folder = tiles[2];
    let middle = folder.rect.x + folder.rect.width * 0.5;
    assert_eq!(
        hit_board(&tiles, middle, 50.0, Some(0), false),
        DropTarget::AddToFolder { slot: 2 }
    );
}

#[test]
fn edges_and_gap_midpoint_reorder() {
    let tiles = row_tiles();
    let t1 = tiles[1];
    assert!(matches!(
        hit_board(&tiles, t1.rect.x + 8.0, 50.0, Some(0), false),
        DropTarget::InsertBefore { slot: 1, .. }
    ));
    assert!(matches!(
        hit_board(&tiles, t1.rect.right() - 8.0, 50.0, Some(0), false),
        DropTarget::InsertAfter { slot: 1, .. }
    ));
    // Gap midpoint between tile 1 and tile 2
    assert!(matches!(
        hit_board(&tiles, t1.rect.right() + 1.0, 50.0, Some(0), false),
        DropTarget::InsertAfter { slot: 1, .. }
    ));
}

#[test]
fn dragging_a_folder_never_groups_or_nests() {
    let tiles = row_tiles();
    let t1 = tiles[1];
    // Left of centre on an app -> InsertBefore
    assert!(matches!(
        hit_board(
            &tiles,
            t1.rect.x + t1.rect.width * 0.45,
            50.0,
            Some(2),
            true
        ),
        DropTarget::InsertBefore { slot: 1, .. }
    ));
    // Right of centre on an app -> InsertAfter
    assert!(matches!(
        hit_board(
            &tiles,
            t1.rect.x + t1.rect.width * 0.55,
            50.0,
            Some(2),
            true
        ),
        DropTarget::InsertAfter { slot: 1, .. }
    ));
}

#[test]
fn self_and_blank_space_return_none() {
    let tiles = row_tiles();
    assert_eq!(
        hit_board(&tiles, 50.0, 50.0, Some(0), false),
        DropTarget::None
    );
    assert_eq!(
        hit_board(&tiles, 50.0, 200.0, Some(0), false),
        DropTarget::None
    );
}

#[test]
fn folder_panel_detects_outside_and_reorders_inside() {
    let panel = Rect::new(100.0, 100.0, 480.0, 220.0);
    let tiles = [
        Rect::new(116.0, 150.0, 110.0, 96.0),
        Rect::new(230.0, 150.0, 110.0, 96.0),
    ];
    assert_eq!(
        hit_folder_panel(panel, &tiles, 50.0, 180.0, 0),
        FolderDrop::OutsidePanel
    );
    assert_eq!(
        hit_folder_panel(panel, &tiles, 150.0, 180.0, 0),
        FolderDrop::None
    );
    assert!(matches!(
        hit_folder_panel(panel, &tiles, 250.0, 180.0, 0),
        FolderDrop::InsertBefore { index: 1, .. }
    ));
    assert!(matches!(
        hit_folder_panel(panel, &tiles, 320.0, 180.0, 0),
        FolderDrop::InsertAfter { index: 1, .. }
    ));
}

#[test]
fn reorder_slot_index_detects_no_ops() {
    assert_eq!(reorder_slot_index(1, 2, false), None);
    assert_eq!(reorder_slot_index(1, 0, true), None);
    assert_eq!(reorder_slot_index(0, 2, false), Some(1));
    assert_eq!(reorder_slot_index(0, 2, true), Some(2));
    assert_eq!(reorder_slot_index(3, 1, false), Some(1));
    assert_eq!(reorder_slot_index(3, 1, true), Some(2));
}
