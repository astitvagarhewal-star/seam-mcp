import React from "react";
import {Composition} from "remotion";
import {SeamLaunch} from "./SeamLaunch";

// 14.0s @ 30fps = 420 frames (matches brag/storyboard.md).
export const RemotionRoot: React.FC = () => {
  return (
    <Composition
      id="SeamLaunch"
      component={SeamLaunch}
      durationInFrames={420}
      fps={30}
      width={1920}
      height={1080}
      defaultProps={{}}
    />
  );
};
