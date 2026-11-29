# Auto LOD (자동 LOD 생성)

## 소개

여러 3D 모델에서 UV와 텍스처를 유지한 OBJ LOD 세트를 생성합니다.

## 사용법

1. 모델 파일을 우클릭해 **3D → Auto LOD**를 실행하거나 `+`로 파일을 추가합니다.
2. **Decimation scale**에서 직전 단계 대비 면 비율을 설정합니다. `0.50`은 단계마다 절반입니다.
3. **Iterations**에서 LOD0을 포함한 전체 단계 수를 설정합니다.
4. **Generate LODs**를 누릅니다.

## 출력

- 각 입력 파일 옆의 `모델명_lod` 폴더에 `모델명_LOD0.obj`, `모델명_LOD1.obj` 순으로 저장합니다.
- 창 아래쪽 **Generate LODs** 왼쪽의 출력 버튼(`→ Next to source (_lod folder)`)이 저장 위치를 보여 주고, 버튼 메뉴의 **Open output folder**로 결과 폴더를 엽니다.
- LOD0은 OBJ로 변환한 원본이며, LOD1부터 직전 단계에 감소 배율을 반복 적용합니다.
- UV가 있는 메시에는 texture-aware decimation을 사용하고 OBJ/MTL/텍스처를 함께 저장합니다.
- UV가 없는 메시도 일반 decimation으로 처리합니다.

## 지원 입력

OBJ, PLY, STL, OFF, GLTF, GLB, FBX

## 의존성

- pymeshlab

## UI 유형

- compact Qt shell
- multi-file list + two LOD controls
