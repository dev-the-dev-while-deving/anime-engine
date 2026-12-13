#!/bin/sh
# Download sample characters (VRM 1.0) for trying Kalaa: the VRoid sample girl ((c) pixiv Inc.) and Seed-san
# ((c) VirtualCast, Inc.), from the VRM consortium's specification repository, both under the VRM Public
# License 1.0 (redistribution and modification allowed, credit not required). They are not part of Kalaa's
# own licence, so they are downloaded rather than kept in the repository.
set -e
out="${1:-samples}"
base=https://raw.githubusercontent.com/vrm-c/vrm-specification/master/samples
mkdir -p "$out"
curl -fL -o "$out/vroid-sample.vrm" "$base/VRM1_Constraint_Twist_Sample/vrm/VRM1_Constraint_Twist_Sample.vrm"
curl -fL -o "$out/Seed-san.vrm" "$base/Seed-san/vrm/Seed-san.vrm"
echo "$out"
