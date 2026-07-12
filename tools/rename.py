from pathlib import Path

def rename_frames(folder: str, dry_run: bool = True):
    path = Path(folder)

    for file in sorted(path.glob("frame_*.jpg")):
        stem = file.stem  # e.g. "frame_001"
        prefix, number = stem.rsplit("_", 1)

        if not number.isdigit():
            print(f"Skip (unexpected name): {file.name}")
            continue

        new_name = f"{prefix}_{int(number):04d}.jpg"
        new_file = file.with_name(new_name)

        if file.name == new_file.name:
            continue

        if new_file.exists():
            print(f"Skip (target already exists): {file.name} -> {new_file.name}")
            continue

        if dry_run:
            print(f"[DRY RUN] {file.name} -> {new_file.name}")
        else:
            print(f"{file.name} -> {new_file.name}")
            file.rename(new_file)

if __name__ == "__main__":
    # Set dry_run=False to actually rename
    rename_frames("models/output2", dry_run=False)