import { toast } from '@/composables/useToast';

export async function copyToolboxText(value) {
  try {
    await navigator.clipboard.writeText(value);
    toast.success('已复制');
  } catch {
    toast.error('复制失败，请手动选择文本');
  }
}
