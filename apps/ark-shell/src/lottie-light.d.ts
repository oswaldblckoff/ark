declare module "lottie-web/build/player/lottie_light" {
  export interface AnimationItem {
    play(): void;
    pause(): void;
    stop(): void;
    destroy(): void;
    goToAndStop(value: number, isFrame?: boolean): void;
    setSpeed(speed: number): void;
    addEventListener(name: string, callback: () => void): void;
  }

  export interface LoadAnimationParams {
    container: Element;
    renderer?: "svg";
    loop?: boolean;
    autoplay?: boolean;
    animationData: unknown;
  }

  const lottieLight: {
    loadAnimation(params: LoadAnimationParams): AnimationItem;
  };

  export default lottieLight;
}
