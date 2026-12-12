#!/bin/sh
# Download a sample VRoid Studio character (VRM 1.0) for trying `kalaa character preview`.
# The model is (c) pixiv Inc., from the VRM consortium's specification repository, under the VRM Public
# License 1.0 (redistribution and modification allowed, credit not required). It is not part of Kalaa's
# own licence, so it is downloaded rather than kept in the repository.
set -e
out="${1:-samples}"
mkdir -p "$out"
curl -fL -o "$out/vroid-sample.vrm" \
  https://raw.githubusercontent.com/vrm-c/vrm-specification/master/samples/VRM1_Constraint_Twist_Sample/vrm/VRM1_Constraint_Twist_Sample.vrm
echo "$out/vroid-sample.vrm"
