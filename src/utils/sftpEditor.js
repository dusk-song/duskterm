// 低延迟路径直接执行文件请求。只有当前编辑器仍然有效且连接确实中断时才重试一次。
export async function runEditorRequest({ ready, current, execute, recover, recoverable }) {
  const connected = await ready();
  if (!current()) return;
  if (!connected) throw new Error('SFTP 会话不可用');
  try {
    return await execute();
  } catch (error) {
    if (!current() || !recoverable(error)) throw error;
    // 不重试指纹确认、冲突和提交结果不确定的操作。
    if (/EDITOR_CONNECT|host key|hostkey|fingerprint|authentication|CAS mismatch|cancelled|verify error|backup error|promote error|recovery copy/i.test(String(error))) throw error;
    if (!await recover() || !current()) throw error;
    return execute();
  }
}

// Ace 的语法分析和折叠在大文档、超长单行上开销较高。仅调整渲染，保留原始文本。
export function usePlainEditor(size, text = '') {
  const threshold = 2 * 1024 * 1024;
  if (size >= threshold || text.length >= threshold) return true;
  const maxLine = 128 * 1024;
  let start = 0;
  while (text.length - start >= maxLine) {
    const end = text.indexOf('\n', start);
    if (end < 0 || end - start >= maxLine) return true;
    start = end + 1;
  }
  return false;
}
