#!/usr/bin/env python3
"""Build an offline viewing index from hash-checked native screen captures and exports."""
import argparse
from html import escape
import json
from pathlib import Path
from measure import sha


STYLE = """
:root{color-scheme:light dark;--bg:#eff6f7;--ink:#102f38;--ice:#076c72;--muted:#476970;--edge:#bfd1d5}
@media(prefers-color-scheme:dark){:root{--bg:#081e24;--ink:#e6f3f5;--ice:#89e6da;--muted:#abc7cb;--edge:#385159}}
*{box-sizing:border-box}
body{margin:0;color:var(--ink);background:var(--bg);font:16px/1.55 system-ui,sans-serif}
main,nav{max-width:1440px;margin:auto;padding:0 clamp(16px,4vw,64px)}
nav{display:flex;align-items:baseline;gap:10px 22px;padding-block:16px;flex-wrap:wrap;border-bottom:1px solid var(--edge)}
nav b{letter-spacing:.02em;margin-right:auto}nav a{text-decoration:none;font-size:14px}
a{color:var(--ice);text-underline-offset:4px}a:hover{text-decoration:underline}
a:focus-visible,video:focus-visible{outline:3px solid var(--ice);outline-offset:3px}
h1{font-size:clamp(24px,3vw,36px);line-height:1.25;margin:28px 0 10px}
h2{font-size:22px;line-height:1.4;margin:28px 0 10px;padding-top:14px;border-top:1px solid var(--edge)}
p{color:var(--muted);max-width:64em;margin:10px 0 18px}
figure{margin:0;min-width:0}
.grid{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:20px 24px}
img,video{display:block;width:100%;height:auto;border:1px solid var(--edge);border-radius:5px}
img{aspect-ratio:16/10;object-fit:contain}video{background:#081a20;aspect-ratio:16/10;object-fit:contain}
figcaption{margin-top:6px;font-size:15px}figcaption a{margin-left:12px;font-size:14px}
footer{padding:30px 0;color:var(--muted)}code{font-size:13px}small{color:var(--muted)}
@media(max-width:820px){.grid{grid-template-columns:1fr}nav b{width:100%}}
"""


def build(root, windows):
    def read(folder, name='summary'):
        item=json.loads((root/folder/(name+'.json')).read_bytes())
        assert item.get('status','PASS')=='PASS'
        return item

    def checked(path, digest):
        file=root/path
        assert file.resolve()==root/path and file.is_file() and sha(file)==digest, path
        return escape('evidence/'+str(path),quote=True)

    desktop=read('desktop-interaction')
    terminal=read('terminal-gallery','screens')
    controls=read('desktop-controls')
    plots=read('publication','report')
    assert desktop['desktop_sha256']==controls['desktop_sha256']
    assert desktop['inputs']==terminal['inputs'] and desktop['drag']['deferred_until_release']
    inputs=desktop['inputs']
    navigation=[('film','录屏'),('tools','桌面工具'),('tracer','Tracer')]
    if windows:
        win=read('windows-real')
        motion=read('windows-motion','motion')
        assert win['desktop_sha256']==motion['session']['desktop_sha256']
        navigation.append(('windows','Windows'))
    navigation.extend([('terminal','终端'),('output','图形导出')])
    items=['<!doctype html><html lang="zh-CN"><meta charset="utf-8">',
           '<meta name="viewport" content="width=device-width,initial-scale=1">',
           '<title>Sophy 0.0.1 · 操作录屏与界面</title><style>'+STYLE+'</style>',
           '<body><nav id="top"><b>Sophy <small>0.0.1</small></b>',
           *[f'<a href="#{key}">{name}</a>' for key,name in navigation],
           '</nav><main><h1 id="film">操作录屏与界面</h1>',
           f'<p>Tracer 实际导入 {inputs["files"]} 条匿名 Delphy 链，包含 {inputs["parameters"]} 个参数，'
           f'逐链去除前 {inputs["removed_per_file"]} 个样本，共保留 {inputs["retained"]:,} 个。'
           '点击图片查看原尺寸，视频可全屏播放。计算结果以原始报告中的完整数值为准。</p><div class="grid">']

    def film(path, title, record, poster):
        url=checked(Path(path)/record['file'],record['sha256'])
        items.append(f'<figure><video preload="none" controls playsinline poster="{poster}" src="{url}"></video>'
                     f'<figcaption>{title}<a href="{url}">MP4</a></figcaption></figure>')

    def shot(group, name):
        folder, record={
            'gui':('desktop-interaction',desktop['screens']),
            'term':('terminal-gallery',terminal['screens']),
            'controls':('desktop-controls',controls['screenshots'])
        }[group] if group!='win' else ('windows-real',win['screens'])
        value=record[name+'.png' if group=='controls' else name]
        return checked(Path(folder)/(name+'.png'),value['sha256'] if isinstance(value,dict) else value)

    def picture(url,title,links=''):
        items.append(f'<figure><a href="{url}"><img loading="lazy" src="{url}" alt="{escape(title)}"></a>'
                     f'<figcaption>{escape(title)}{links}</figcaption></figure>')

    def section(key,title,note):
        items.append(f'</div><h2 id="{key}">{title}</h2><p>{note}</p><div class="grid">')

    if windows:
        def example(mode,title):
            film('windows-motion',title,motion['modes'][mode]['video'],shot('win','chain-menu-dark'))
        example('on','Windows · 快速点击、按住、松开、菜单展开与收起')
    film('desktop-interaction','Linux · 拖选、反选与标签切换',desktop['recording'],shot('gui','comparison'))
    film('terminal-gallery','xterm · 选择多个文件、监控全部参数',terminal['recording'],shot('term','monitor'))
    if windows:
        picture(shot('win','chain-menu-dark'),'Windows · 链选择菜单',
                '<a href="evidence/windows-motion/motion.json">逐帧记录</a>')

    section('tools','桌面工具','Linux 原生窗口。树注释使用公开树夹具，人口史使用生成的校验日志。')
    for name,title in [('logcombiner','LogCombiner'),('estimates','Tracer'),('treeannotator','TreeAnnotator'),
                       ('loganalyzer','LogAnalyzer'),('monitor','Live Monitor'),('history','Demography'),
                       ('expanded-navigation','展开工具名称'),('settings','Settings')]:
        picture(shot('controls' if name=='history' else 'gui',name),title)
    section('tracer','Tracer','拖动时只更新高亮。松手后共用同一组选中参数，可直接切换分析视图。')
    for name,title in [('comparison','Estimates · 多参数'),('skygrid-kde','Marginal Density · 核密度'),
                       ('skygrid-histogram','直方图'),('skygrid-violin','小提琴图'),
                       ('joint','Joint-Marginal · 散点图'),('correlations','相关性矩阵'),
                       ('trace-dark','Trace · 分链'),('trace-overlay','Trace · 叠加')]:
        picture(shot('gui',name),title)
    if windows:
        section('windows','Windows WebView2','使用同一数据和控件，分别检查应用与系统的减少动态效果设置。'
                '系统偏好只在专用测试会话中模拟。')
        example('off','应用内关闭动态效果')
        example('system','模拟系统减少动态效果')
        for name,title in [('chain-menu-light','浅色菜单'),('trace','分链轨迹'),
                           ('compare','多参数比较'),('export-picker','导出设置')]:
            picture(shot('win',name),title)
    section('terminal','终端','按 Insert 打开文件列表，空格勾选，回车应用。Live Monitor 默认选取全部数值参数。'
            '按 v 选列，大写 A 恢复自动选择。')
    for name,title in [('files-multi','多文件选择'),('columns','参数筛选'),('monitor','全部参数'),
                       ('monitor-chain','切换链'),('estimates','Estimates'),('trace-light','Trace')]:
        picture(shot('term',name),title)
    section('output','导出与预览','双主题校验使用生成的连续变量、离散变量和分页输入。'
            '每个绘图区内的 X、Y 轴等长。下方链接提供原始矢量文件。')
    for name,title in [('density','后验分布'),('violin','小提琴图'),('scatter','联合分布'),('trace','轨迹')]:
        case,=[c for c in plots['cases'] if c['name']==name and c['theme']=='light']
        prefix='publication/light-'+name+'.'
        links=''.join(f'<a href="{checked(prefix+ext,case[ext])}">{ext.upper()}</a>' for ext in ('svg','pdf'))
        picture(checked(prefix+'png',case['screen']),title,links)
    items.append('</div><footer><a href="#top">返回顶部</a> · '
                 '<a href="evidence/desktop-interaction/summary.json">交互检查</a> · '
                 '<a href="evidence/publication/report.json">图形检查</a></footer></main></body></html>')
    return '\n'.join(items)+'\n'


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--windows',action='store_true')
    parser.add_argument('--reports',type=Path,default=Path('reports'))
    args=parser.parse_args()
    assert __debug__
    target=args.reports/'INTERFACES.html'
    html=build((args.reports/'evidence').resolve(),args.windows)
    with target.open('x',encoding='utf8') as out:
        out.write(html)
    print(target,html.count('<video '),'videos',html.count('<img '),'images')
