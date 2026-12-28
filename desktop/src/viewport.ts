import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { ViewPreset } from "./types";

export class CadViewport {
  private container: HTMLElement;
  private renderer: THREE.WebGLRenderer;
  private scene: THREE.Scene;
  private perspCamera: THREE.PerspectiveCamera;
  private orthoCamera: THREE.OrthographicCamera;
  private activeCamera: THREE.PerspectiveCamera | THREE.OrthographicCamera;
  private controls: OrbitControls;
  private meshObject: THREE.Mesh | null = null;
  private axesGroup: THREE.Group;
  private gridHelper: THREE.GridHelper;
  private axesVisible = true;
  private compassScene: THREE.Scene;
  private compassCamera: THREE.PerspectiveCamera;
  private compassRoot: THREE.Group;
  private compassVisible = true;
  private compassDisposables: Array<{ dispose: () => void }> = [];
  private isOrtho = false;
  private hasFramedOnce = false;
  private resizeObserver: ResizeObserver;
  private animationFrameId = 0;
  private orthoSize = 60;
  private needsRender = true;
  private viewportWidth = 1;
  private viewportHeight = 1;

  constructor(container: HTMLElement) {
    this.container = container;
    this.viewportWidth = Math.max(container.clientWidth, 1);
    this.viewportHeight = Math.max(container.clientHeight, 1);

    this.renderer = new THREE.WebGLRenderer({ antialias: true });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    this.renderer.setSize(this.viewportWidth, this.viewportHeight);
    this.renderer.setClearColor(0x0d1017, 1);
    this.renderer.autoClear = false;
    container.appendChild(this.renderer.domElement);

    this.scene = new THREE.Scene();

    this.perspCamera = new THREE.PerspectiveCamera(
      40,
      this.viewportWidth / this.viewportHeight,
      0.1,
      10000
    );
    this.perspCamera.up.set(0, 0, 1);
    this.perspCamera.position.set(60, -60, 45);

    const aspect = this.viewportWidth / this.viewportHeight;
    this.orthoCamera = new THREE.OrthographicCamera(
      (-this.orthoSize * aspect) / 2,
      (this.orthoSize * aspect) / 2,
      this.orthoSize / 2,
      -this.orthoSize / 2,
      0.1,
      10000
    );
    this.orthoCamera.up.set(0, 0, 1);
    this.orthoCamera.position.copy(this.perspCamera.position);

    this.activeCamera = this.perspCamera;

    this.controls = new OrbitControls(this.activeCamera, this.renderer.domElement);
    this.controls.enableDamping = true;
    this.controls.dampingFactor = 0.08;
    this.controls.target.set(0, 0, 0);
    this.controls.addEventListener("change", () => {
      this.needsRender = true;
    });

    const hemi = new THREE.HemisphereLight(0xdbeafe, 0x1e293b, 0.9);
    hemi.position.set(0, 0, 100);
    this.scene.add(hemi);

    const key = new THREE.DirectionalLight(0xffffff, 1.15);
    key.position.set(80, -60, 120);
    this.scene.add(key);

    const fill = new THREE.DirectionalLight(0x93c5fd, 0.45);
    fill.position.set(-90, 80, 40);
    this.scene.add(fill);

    const rim = new THREE.DirectionalLight(0xe2e8f0, 0.35);
    rim.position.set(0, 90, -60);
    this.scene.add(rim);

    this.gridHelper = new THREE.GridHelper(200, 20, 0x334155, 0x1e293b);
    this.gridHelper.rotation.x = Math.PI / 2;
    this.scene.add(this.gridHelper);

    this.axesGroup = this.buildAxesGroup(0);
    this.scene.add(this.axesGroup);

    this.compassScene = new THREE.Scene();
    this.compassCamera = new THREE.PerspectiveCamera(35, 1, 0.1, 20);
    this.compassCamera.position.set(0, 0, 6.5);
    this.compassRoot = this.buildCompassRoot();
    this.compassScene.add(this.compassRoot);

    this.resizeObserver = new ResizeObserver(() => this.handleResize());
    this.resizeObserver.observe(container);

    this.animate();
  }

  private buildAxesGroup(halfExtent: number): THREE.Group {
    const group = new THREE.Group();
    group.visible = this.axesVisible;

    const range = Math.min(Math.max(halfExtent * 2.5, 30), 200);
    const count = Math.floor(range);

    const axes: Array<{
      axis: "x" | "y" | "z";
      color: number;
      css: string;
    }> = [
      { axis: "x", color: 0xef4444, css: "#f87171" },
      { axis: "y", color: 0x22c55e, css: "#4ade80" },
      { axis: "z", color: 0x3b82f6, css: "#60a5fa" },
    ];

    const labelStep = range <= 60 ? 10 : range <= 120 ? 20 : 50;
    const labelHeight = Math.max(2.6, range * 0.045);

    for (const { axis, color, css } of axes) {
      const vertices: number[] = [];

      if (axis === "x") {
        vertices.push(-range, 0, 0, range, 0, 0);
      } else if (axis === "y") {
        vertices.push(0, -range, 0, 0, range, 0);
      } else {
        vertices.push(0, 0, -range, 0, 0, range);
      }

      for (let i = -count; i <= count; i++) {
        if (i === 0) continue;
        const tickHalf = i % 10 === 0 ? 1.5 : 0.6;
        if (axis === "x") {
          vertices.push(i, -tickHalf, 0, i, tickHalf, 0);
        } else if (axis === "y") {
          vertices.push(-tickHalf, i, 0, tickHalf, i, 0);
        } else {
          vertices.push(-tickHalf, 0, i, tickHalf, 0, i);
        }

        if (i % labelStep === 0) {
          const sprite = this.createTickLabelSprite(String(i), css, labelHeight);
          if (axis === "x") {
            sprite.position.set(i, -2.6, 0);
          } else if (axis === "y") {
            sprite.position.set(-2.6, i, 0);
          } else {
            sprite.position.set(-2.6, 0, i);
          }
          group.add(sprite);
        }
      }

      const geometry = new THREE.BufferGeometry();
      geometry.setAttribute(
        "position",
        new THREE.Float32BufferAttribute(vertices, 3)
      );
      const material = new THREE.LineBasicMaterial({ color });
      group.add(new THREE.LineSegments(geometry, material));
    }

    return group;
  }

  private createTickLabelSprite(
    label: string,
    color: string,
    height: number
  ): THREE.Sprite {
    const canvas = document.createElement("canvas");
    canvas.width = 96;
    canvas.height = 48;
    const ctx = canvas.getContext("2d");
    if (ctx) {
      ctx.font = "600 28px -apple-system, BlinkMacSystemFont, sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillStyle = color;
      ctx.fillText(label, 48, 24);
    }
    const texture = new THREE.CanvasTexture(canvas);
    const material = new THREE.SpriteMaterial({
      map: texture,
      transparent: true,
      depthWrite: false,
    });
    const sprite = new THREE.Sprite(material);
    sprite.scale.set(height * 2, height, 1);
    return sprite;
  }

  private disposeMaterial(material: THREE.Material | THREE.Material[]): void {
    if (Array.isArray(material)) {
      for (const mat of material) mat.dispose();
    } else {
      material.dispose();
    }
  }

  private disposeMeshObject(): void {
    if (!this.meshObject) return;
    this.scene.remove(this.meshObject);
    this.meshObject.geometry.dispose();
    this.disposeMaterial(this.meshObject.material);
    this.meshObject = null;
  }

  private disposeAxesGroup(group: THREE.Group): void {
    for (const child of group.children) {
      if (child instanceof THREE.LineSegments) {
        child.geometry.dispose();
        this.disposeMaterial(child.material);
      } else if (child instanceof THREE.Sprite) {
        child.material.map?.dispose();
        child.material.dispose();
      }
    }
  }

  private rebuildAxes(halfExtent: number): void {
    this.scene.remove(this.axesGroup);
    this.disposeAxesGroup(this.axesGroup);
    this.axesGroup = this.buildAxesGroup(halfExtent);
    this.scene.add(this.axesGroup);
  }

  private createAxisLabelSprite(label: string, color: string): THREE.Sprite {
    const canvas = document.createElement("canvas");
    canvas.width = 64;
    canvas.height = 64;
    const ctx = canvas.getContext("2d");
    if (ctx) {
      ctx.font = "bold 44px -apple-system, BlinkMacSystemFont, sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillStyle = color;
      ctx.fillText(label, 32, 34);
    }
    const texture = new THREE.CanvasTexture(canvas);
    const material = new THREE.SpriteMaterial({
      map: texture,
      depthTest: false,
      transparent: true,
    });
    this.compassDisposables.push(texture, material);
    const sprite = new THREE.Sprite(material);
    sprite.scale.set(0.55, 0.55, 1);
    return sprite;
  }

  private buildCompassRoot(): THREE.Group {
    const root = new THREE.Group();

    const centerGeo = new THREE.SphereGeometry(0.14, 16, 16);
    const centerMat = new THREE.MeshBasicMaterial({ color: 0x475569 });
    this.compassDisposables.push(centerGeo, centerMat);
    root.add(new THREE.Mesh(centerGeo, centerMat));

    const rodGeo = new THREE.CylinderGeometry(0.055, 0.055, 1.0, 12);
    const coneGeo = new THREE.ConeGeometry(0.14, 0.34, 12);
    this.compassDisposables.push(rodGeo, coneGeo);

    const defs: Array<{
      label: string;
      hex: number;
      css: string;
      dir: THREE.Vector3;
      rotAxis: THREE.Vector3;
      rotAngle: number;
    }> = [
      {
        label: "X",
        hex: 0xef4444,
        css: "#ef4444",
        dir: new THREE.Vector3(1, 0, 0),
        rotAxis: new THREE.Vector3(0, 0, 1),
        rotAngle: -Math.PI / 2,
      },
      {
        label: "Y",
        hex: 0x22c55e,
        css: "#22c55e",
        dir: new THREE.Vector3(0, 1, 0),
        rotAxis: new THREE.Vector3(0, 0, 1),
        rotAngle: 0,
      },
      {
        label: "Z",
        hex: 0x3b82f6,
        css: "#3b82f6",
        dir: new THREE.Vector3(0, 0, 1),
        rotAxis: new THREE.Vector3(1, 0, 0),
        rotAngle: Math.PI / 2,
      },
    ];

    for (const def of defs) {
      const mat = new THREE.MeshBasicMaterial({ color: def.hex });
      this.compassDisposables.push(mat);

      const rod = new THREE.Mesh(rodGeo, mat);
      rod.position.copy(def.dir).multiplyScalar(0.5);
      if (def.rotAngle !== 0) {
        rod.quaternion.setFromAxisAngle(def.rotAxis, def.rotAngle);
      }
      root.add(rod);

      const cone = new THREE.Mesh(coneGeo, mat);
      cone.position.copy(def.dir).multiplyScalar(1.17);
      if (def.rotAngle !== 0) {
        cone.quaternion.setFromAxisAngle(def.rotAxis, def.rotAngle);
      }
      root.add(cone);

      const sprite = this.createAxisLabelSprite(def.label, def.css);
      sprite.position.copy(def.dir).multiplyScalar(1.55);
      root.add(sprite);
    }

    return root;
  }

  private animate = () => {
    this.animationFrameId = requestAnimationFrame(this.animate);
    const moved = this.controls.update();
    if (!this.needsRender && !moved) return;
    this.needsRender = false;

    this.renderer.setScissorTest(false);
    this.renderer.setViewport(0, 0, this.viewportWidth, this.viewportHeight);
    this.renderer.clear(true, true, true);
    this.renderer.render(this.scene, this.activeCamera);

    if (this.compassVisible && this.viewportWidth >= 120 && this.viewportHeight >= 120) {
      const compassSize = 96;
      const margin = 12;
      this.renderer.setScissorTest(true);
      this.renderer.setViewport(margin, margin, compassSize, compassSize);
      this.renderer.setScissor(margin, margin, compassSize, compassSize);
      this.renderer.clearDepth();
      this.compassRoot.quaternion.copy(this.activeCamera.quaternion).invert();
      this.renderer.render(this.compassScene, this.compassCamera);
      this.renderer.setScissorTest(false);
    }
  };

  private handleResize(): void {
    this.viewportWidth = Math.max(this.container.clientWidth, 1);
    this.viewportHeight = Math.max(this.container.clientHeight, 1);
    const aspect = this.viewportWidth / this.viewportHeight;

    this.renderer.setSize(this.viewportWidth, this.viewportHeight);
    this.perspCamera.aspect = aspect;
    this.perspCamera.updateProjectionMatrix();

    this.orthoCamera.left = (-this.orthoSize * aspect) / 2;
    this.orthoCamera.right = (this.orthoSize * aspect) / 2;
    this.orthoCamera.top = this.orthoSize / 2;
    this.orthoCamera.bottom = -this.orthoSize / 2;
    this.orthoCamera.updateProjectionMatrix();
    this.needsRender = true;
  }

  setMesh(positions: Float32Array, indices: Uint32Array): void {
    this.disposeMeshObject();

    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute("position", new THREE.BufferAttribute(positions, 3));
    geometry.setIndex(new THREE.BufferAttribute(indices, 1));
    geometry.computeBoundingBox();
    geometry.computeBoundingSphere();

    const material = new THREE.MeshStandardMaterial({
      color: 0x60a5fa,
      roughness: 0.42,
      metalness: 0.12,
      flatShading: true,
      side: THREE.DoubleSide,
    });

    this.meshObject = new THREE.Mesh(geometry, material);
    this.scene.add(this.meshObject);

    let halfExtent = 0;
    const box = geometry.boundingBox;
    if (box && !box.isEmpty()) {
      halfExtent = Math.max(
        Math.abs(box.min.x),
        Math.abs(box.max.x),
        Math.abs(box.min.y),
        Math.abs(box.max.y),
        Math.abs(box.min.z),
        Math.abs(box.max.z)
      );
    }
    this.rebuildAxes(halfExtent);

    if (!this.hasFramedOnce) {
      this.fitToMesh();
      this.hasFramedOnce = true;
    }
    this.needsRender = true;
  }

  clearMesh(): void {
    this.disposeMeshObject();
    this.rebuildAxes(0);
    this.needsRender = true;
  }

  getMeshDimensions(): { x: number; y: number; z: number } | null {
    if (!this.meshObject) return null;
    const box = new THREE.Box3().setFromObject(this.meshObject);
    if (box.isEmpty()) return null;
    const size = box.getSize(new THREE.Vector3());
    return { x: size.x, y: size.y, z: size.z };
  }

  fitToMesh(): void {
    if (!this.meshObject) return;
    const box = new THREE.Box3().setFromObject(this.meshObject);
    if (box.isEmpty()) return;

    const center = box.getCenter(new THREE.Vector3());
    const size = box.getSize(new THREE.Vector3());
    const maxDim = Math.max(size.x, size.y, size.z, 1);
    const dir = this.activeCamera.position
      .clone()
      .sub(this.controls.target)
      .normalize();
    if (dir.lengthSq() < 1e-6) {
      dir.set(1, -1, 0.75).normalize();
    }
    const distance = maxDim * 3.1;
    this.controls.target.copy(center);
    this.activeCamera.position.copy(center).addScaledVector(dir, distance);
    this.orthoSize = maxDim * 2.4;
    this.handleResize();
    this.controls.update();
    this.needsRender = true;
  }

  applyPreset(preset: ViewPreset): void {
    let center = new THREE.Vector3(0, 0, 0);
    let distance = 90;
    if (this.meshObject) {
      const box = new THREE.Box3().setFromObject(this.meshObject);
      if (!box.isEmpty()) {
        center = box.getCenter(new THREE.Vector3());
        const size = box.getSize(new THREE.Vector3());
        const maxDim = Math.max(size.x, size.y, size.z, 1);
        distance = maxDim * 3.1;
        this.orthoSize = maxDim * 2.4;
      }
    }

    const dir = new THREE.Vector3();
    let up = new THREE.Vector3(0, 0, 1);
    switch (preset) {
      case "iso":
        dir.set(1, -1, 0.75).normalize();
        break;
      case "front":
        dir.set(0, -1, 0);
        break;
      case "back":
        dir.set(0, 1, 0);
        break;
      case "left":
        dir.set(-1, 0, 0);
        break;
      case "right":
        dir.set(1, 0, 0);
        break;
      case "top":
        dir.set(0, 0, 1);
        up = new THREE.Vector3(0, 1, 0);
        break;
      case "bottom":
        dir.set(0, 0, -1);
        up = new THREE.Vector3(0, -1, 0);
        break;
    }

    this.activeCamera.up.copy(up);
    this.controls.target.copy(center);
    this.activeCamera.position.copy(center).addScaledVector(dir, distance);
    this.handleResize();
    this.controls.update();
  }

  toggleProjection(): boolean {
    const prevPos = this.activeCamera.position.clone();
    const prevUp = this.activeCamera.up.clone();
    const target = this.controls.target.clone();

    this.isOrtho = !this.isOrtho;
    this.activeCamera = this.isOrtho ? this.orthoCamera : this.perspCamera;
    this.activeCamera.position.copy(prevPos);
    this.activeCamera.up.copy(prevUp);
    this.controls.object = this.activeCamera;
    this.controls.target.copy(target);
    this.handleResize();
    this.controls.update();
    return this.isOrtho;
  }

  setAxesVisible(visible: boolean): void {
    this.axesVisible = visible;
    this.axesGroup.visible = visible;
    this.gridHelper.visible = visible;
    this.needsRender = true;
  }

  setCompassVisible(visible: boolean): void {
    this.compassVisible = visible;
    this.needsRender = true;
  }

  destroy(): void {
    cancelAnimationFrame(this.animationFrameId);
    this.resizeObserver.disconnect();
    this.disposeMeshObject();
    this.gridHelper.geometry.dispose();
    this.disposeMaterial(this.gridHelper.material);
    this.disposeAxesGroup(this.axesGroup);
    for (const item of this.compassDisposables) {
      item.dispose();
    }
    this.controls.dispose();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
