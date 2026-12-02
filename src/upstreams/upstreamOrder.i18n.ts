import { messages } from "@/i18n";

export const upstreamOrderText = messages(
  {
    up: "上移",
    down: "下移",
    reset: "恢复配置顺序",
    storageError: "无法保存列表顺序",
  },
  {
    up: "Move up",
    down: "Move down",
    reset: "Restore configuration order",
    storageError: "Could not save the list order",
  },
  {
    "zh-Hant": {
      up: "上移",
      down: "下移",
      reset: "恢復設定順序",
      storageError: "無法儲存列表順序",
    },
    ko: {
      up: "위로 이동",
      down: "아래로 이동",
      reset: "설정 순서 복원",
      storageError: "목록 순서를 저장할 수 없습니다",
    },
    es: {
      up: "Subir",
      down: "Bajar",
      reset: "Restaurar el orden de la configuración",
      storageError: "No se pudo guardar el orden de la lista",
    },
  },
);
