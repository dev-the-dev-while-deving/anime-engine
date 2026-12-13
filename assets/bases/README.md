# Base bodies

`makehuman-female.glb` and `makehuman-male.glb` are made from [MakeHuman](https://github.com/makehumancommunity/makehuman)'s
base mesh (hm08), default skeleton, default weights and targets. Those assets are released under **CC0 1.0** by the
MakeHuman team (see `LICENSE.ASSETS.md` in their repository). No MakeHuman code is used.

Rebuild them from a MakeHuman checkout:

```sh
git clone --depth 1 https://github.com/makehumancommunity/makehuman
kalaa character import-makehuman makehuman/makehuman/data --gender 0 -o assets/bases/makehuman-female.glb
kalaa character import-makehuman makehuman/makehuman/data --gender 1 -o assets/bases/makehuman-male.glb
```

Any skinned glTF whose joints use the VRM humanoid names (`hips`, `spine`, `chest`, `upperChest`, `neck`, `head`,
`leftUpperArm`, ...) and whose body mesh is named `body` works as a base, including one sculpted in Blender. Shape
sliders are its morph targets (Blender shape keys), by name.
