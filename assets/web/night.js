// 剪贴板不可用时选中安装命令，便于手动复制。
const button = document.querySelector('button');
const command = document.querySelector('code');
button.addEventListener('click', async () => {
  try {
    await navigator.clipboard.writeText(command.textContent);
    button.textContent = '已复制';
  } catch {
    window.getSelection().selectAllChildren(command);
    button.textContent = '请手动复制';
  }
});
