# OpenLords2 Workspace Rules

## Build Output (Mandatory)

- **Always place the compiled Windows executable at the repository root:** Whenever compiling or rebuilding the Windows release binary (`l2-game.exe`), ALWAYS copy it directly to `/srv/projects/OpenLords2/OpenLordsII.exe` (overwriting any previous copy) as part of the build step.
- Verify the binary carries a clean uppercase 8-character commit stamp (no `-DIRTY`) by committing changes before running the Windows release build.
- Never commit `.exe` files or any assets from `Lords of the Realm II/` or `Lords of the Realm III/`.
