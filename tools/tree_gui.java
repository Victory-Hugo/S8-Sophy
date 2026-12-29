// Test-only driver for the unmodified Swing and JavaFX releases.
// Run in a private Xvfb display. Only public UI controls are used.
import java.awt.*;
import java.awt.datatransfer.*;
import java.awt.event.InputEvent;
import java.awt.event.MouseAdapter;
import java.awt.event.MouseEvent;
import java.awt.event.KeyEvent;
import java.io.*;
import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;
import java.util.List;
import java.util.concurrent.*;
import java.util.concurrent.atomic.AtomicBoolean;
import javax.swing.*;

class TreeGui {
    static final PrintStream out = System.err; // both applications redirect later
    static final Map<String,String> opt = new LinkedHashMap<>();
    static final String[] topoX = {"hipstr","mrhipstr","mcc","majority","target"};
    static final String[] heightX = {"mean","median","ca"};
    static final Map<String,String> topoFx = Map.of(
        "mcc","Maximum clade credibility tree","mscc","Maximum sum of clade credibilities","target","User target tree");
    static final Map<String,String> heightFx = Map.of(
        "mean","Mean heights","median","Median heights","ca","Common Ancestor heights","keep","Keep target heights");
    static Robot keys;
    static String get(String id,String fallback) {return opt.getOrDefault(id,fallback);}
    static boolean flag(String id) {return Boolean.parseBoolean(get(id,"false"));}
    static void log(String s) {out.println(s.replace(System.getProperty("user.dir"),"."));out.flush();}
    static void check(boolean ok,String msg) {if(!ok)throw new AssertionError(msg);}
    static <T>T awt(Callable<T> task)throws Exception {
        FutureTask<T> f=new FutureTask<>(task);
        EventQueue.invokeLater(f);
        return f.get(8,TimeUnit.SECONDS);
    }
    static <T>T fx(Callable<T> task)throws Exception {
        FutureTask<T> f=new FutureTask<>(task);
        Class.forName("javafx.application.Platform").getMethod("runLater",Runnable.class).invoke(null,f);
        return f.get(8,TimeUnit.SECONDS);
    }
    static void chord(int... codes){
        for(int k:codes)keys.keyPress(k);
        for(int i=codes.length-1;i>=0;i--)keys.keyRelease(codes[i]);
    }
    static void pathKeys(String name,boolean location)throws Exception{
        String value=Path.of(name).toAbsolutePath().normalize().toString();
        Toolkit.getDefaultToolkit().getSystemClipboard().setContents(new StringSelection(value),null);
        if(location){
            chord(KeyEvent.VK_CONTROL,KeyEvent.VK_L);
            Thread.sleep(130);
        }
        chord(KeyEvent.VK_CONTROL,KeyEvent.VK_A);
        chord(KeyEvent.VK_CONTROL,KeyEvent.VK_V);
        Thread.sleep(260);
        chord(KeyEvent.VK_ENTER);
    }

    static List<Component> all(Component c){
        List<Component> result=new ArrayList<>();
        result.add(c);
        if(c instanceof Container box){
            for(Component child:box.getComponents()){result.addAll(all(child));}
        }
        return result;
    }
    static <T> List<T> controls(Component root,Class<T> type){
        return all(root).stream().filter(type::isInstance).map(type::cast).filter(c->((Component)c).isShowing()).toList();
    }
    static JDialog swingDialog() throws Exception{
        for(int i=0;i<120;i++){
            JDialog d=awt(()->{
                for(Window w:Window.getWindows()){
                    if(w instanceof JDialog dialog && dialog.isShowing()&&dialog.getTitle().contains("TreeAnnotator"))return dialog;
                }
                return null;
            });
            if(d!=null)return d;
            Thread.sleep(80);
        }
        throw new AssertionError("missing TreeAnnotator Swing dialog");
    }
    static void swingFile(JDialog d,int which,String file)throws Exception{
        JButton choose=awt(()->controls(d,JButton.class).stream().filter(b->b.getText().startsWith("Choose")).toList().get(which));
        check(choose.isEnabled(),"file picker disabled");
        EventQueue.invokeLater(choose::doClick);
        for(int i=0;i<70;i++){
            boolean showing=awt(()->Arrays.stream(Window.getWindows()).anyMatch(w->w instanceof FileDialog&&w.isShowing()));
            if(showing)break;
            Thread.sleep(40);
        }
        Thread.sleep(430);
        awt(()->{
            for(Window w:Window.getWindows())if(w instanceof FileDialog fd&&fd.isShowing()){
                log("DIALOG\t"+fd.getTitle()+" "+w.getBounds()+" active="+w.isActive()+" focused="+w.isFocused());
                fd.toFront();fd.requestFocus();
            }
            return null;
        });
        pathKeys(file,true);
        for(int i=0;i<70;i++){
            if(awt(()->controls(d,JTextField.class).stream().anyMatch(c->c.getText().equals(Path.of(file).getFileName().toString())))){
                log("PICK\t"+which+"\t"+Path.of(file).getFileName());return;
            }
            if(i==12)chord(KeyEvent.VK_ENTER);
            Thread.sleep(40);
        }
        throw new AssertionError("file picker did not accept "+which);
    }
    // An external drag source avoids a race between AWT modality and an
    // auxiliary frame in the release JVM. The target still handles native
    // file-list DnD through the stock public UI on a private X display.
    static void dragSource(File input,int tx,int ty)throws Exception{
        keys=new Robot();keys.setAutoDelay(28);
        CountDownLatch accepted=new CountDownLatch(1);
        AtomicBoolean copyReady=new AtomicBoolean();
        java.awt.dnd.DragSource.getDefaultDragSource().addDragSourceListener(
            new java.awt.dnd.DragSourceAdapter(){
                public void dragEnter(java.awt.dnd.DragSourceDragEvent e){dragOver(e);}
                public void dropActionChanged(java.awt.dnd.DragSourceDragEvent e){dragOver(e);}
                public void dragOver(java.awt.dnd.DragSourceDragEvent e){
                    copyReady.set((e.getDropAction()&java.awt.dnd.DnDConstants.ACTION_COPY)!=0);
                }
                public void dragExit(java.awt.dnd.DragSourceEvent e){copyReady.set(false);}
                public void dragDropEnd(java.awt.dnd.DragSourceDropEvent e){
                    log("TRANSFER\t"+e.getDropSuccess());
                    if(e.getDropSuccess())accepted.countDown();
                }
            });
        JFrame frame=awt(()->{
            JFrame f=new JFrame("Drop fixture");
            JLabel source=new JLabel("Drag file",SwingConstants.CENTER);
            source.setTransferHandler(new TransferHandler(){
                public int getSourceActions(JComponent c){return COPY;}
                protected Transferable createTransferable(JComponent c){
                    return new Transferable(){
                        public DataFlavor[] getTransferDataFlavors(){return new DataFlavor[]{DataFlavor.javaFileListFlavor};}
                        public boolean isDataFlavorSupported(DataFlavor f){return DataFlavor.javaFileListFlavor.equals(f);}
                        public Object getTransferData(DataFlavor f){return List.of(input);}
                    };
                }
            });
            source.addMouseListener(new MouseAdapter(){
                public void mousePressed(MouseEvent e){source.getTransferHandler().exportAsDrag(source,e,TransferHandler.COPY);}
            });
            f.setUndecorated(true);f.setContentPane(source);f.setBounds(45,480,160,105);f.setVisible(true);return f;
        });
        try{
            keys.waitForIdle();
            Toolkit.getDefaultToolkit().sync();
            keys.delay(200);
            Point origin=awt(()->frame.getContentPane().getLocationOnScreen());
            int x=origin.x+65,y=origin.y+45;
            keys.mouseMove(x,y);
            keys.waitForIdle();
            keys.mousePress(InputEvent.BUTTON1_DOWN_MASK);
            try{
                keys.delay(250);
                // Keep one continuous gesture. The X server can coalesce
                // moves, so the last robot move alone is not a drop permit.
                // Approach horizontally inside the input field and wait
                // for the other JVM to negotiate COPY over native Xdnd.
                for(int i=1;i<=36;i++) keys.mouseMove(x+(tx-30-x)*i/36,y+(ty-y)*i/36);
                for(int dx=28;dx>=0;dx-=2)keys.mouseMove(tx-dx,ty);
                long deadline=System.nanoTime()+TimeUnit.SECONDS.toNanos(3);
                int offset=1;
                while(!copyReady.get() && System.nanoTime()<deadline){
                    keys.mouseMove(tx+offset,ty);
                    offset=-offset;
                    keys.delay(45);
                }
                check(copyReady.get(),"target did not acknowledge native file copy");
                log("DRAG_READY\tCOPY");
            }finally{keys.mouseRelease(InputEvent.BUTTON1_DOWN_MASK);}
            check(accepted.await(4,TimeUnit.SECONDS),"native drag was not accepted");
        }finally{awt(()->{frame.dispose();return null;});}
    }
    static Point dropPoint(JTextField target)throws Exception{
        // isShowing() may be true before the X server positions the modal
        // window. Check that the pointer is actually over its input before
        // handing a single real drag to the separate source process.
        Point previous=null;
        for(int i=0;i<24;i++){
            keys.waitForIdle();
            Point center=awt(()->{
                check(target.getDropTarget()!=null&&target.getDropTarget().isActive(),"no drop listener");
                Point at=target.getLocationOnScreen();
                return new Point(at.x+target.getWidth()/2,at.y+target.getHeight()/2);
            });
            keys.mouseMove(center.x,center.y);
            keys.waitForIdle();
            boolean hit=awt(()->{
                Point pointer=target.getMousePosition();
                return pointer!=null && Math.abs(pointer.x-target.getWidth()/2)<=1
                    && Math.abs(pointer.y-target.getHeight()/2)<=1 && target.isValid();
            });
            log("DROP_HIT\t"+center.x+","+center.y+"\t"+hit);
            if(hit&&center.equals(previous))return center;
            previous=hit?center:null;
            keys.delay(40);
        }
        throw new AssertionError("cannot verify input field at the drop point");
    }
    static void dropInput(JDialog d,String file)throws Exception{
        File input=Path.of(file).toAbsolutePath().toFile();
        JTextField target=awt(()->controls(d,JTextField.class).get(4));
        Point p=dropPoint(target);
        Process source=new ProcessBuilder(Path.of(System.getProperty("java.home"),"bin","java").toString(),
                "-cp",System.getProperty("java.class.path"),"TreeGui","drag-source",input.getPath(),
                Integer.toString(p.x),Integer.toString(p.y)).inheritIO().start();
        try{
            check(source.waitFor(12,TimeUnit.SECONDS)&&source.exitValue()==0,"external file drop failed");
        }finally{if(source.isAlive())source.destroyForcibly();}
        for (int i = 0; i < 60; i++) {
            if (awt(()->controls(d,JTextField.class).get(4).getText().equals(input.getName()))) {
                log("DROP\t"+input.getName());
                return;
            }
            Thread.sleep(50);
        }
        throw new AssertionError("file drop rejected");
    }
    static void configureX()throws Exception{
        JDialog d=swingDialog();
        awt(()->{
            log("WINDOW\t"+d.getTitle());
            var combos=controls(d,JComboBox.class);
            for(JComboBox box:combos){
                var items=new ArrayList<String>();
                for(int i=0;i<box.getItemCount();i++)items.add(box.getItemAt(i).toString());
                log("OPTIONS\t"+box.getSelectedItem()+"\t"+items);
            }
            check(combos.size()==3,"expected topology, height and HPD controls");
            var texts=controls(d,JTextField.class);
            var radio=controls(d,JRadioButton.class);
            var kde=controls(d,JCheckBox.class).get(0);
            var pickers=controls(d,JButton.class).stream().filter(b->b.getText().startsWith("Choose")).toList();
            log("DEFAULT\t"+texts.stream().map(t->t.getText()+"/"+t.isEnabled()).toList()+"\tkde="+kde.isSelected());
            check(!pickers.get(0).isEnabled(),"target initially enabled");
            int kind=flag("trees")?1:0;
            if(!radio.get(kind).isSelected())radio.get(kind).doClick();
            check(texts.get(kind).isEnabled()&&!texts.get(1-kind).isEnabled(),"burn-in radio mismatch");
            texts.get(kind).setText(get("burn","0"));
            texts.get(2).setText(get("limit","0.0"));
            int top=List.of(topoX).indexOf(get("topology","hipstr"));
            combos.get(0).setSelectedIndex(top);
            combos.get(1).setSelectedIndex(List.of(heightX).indexOf(get("height","mean")));
            combos.get(2).setSelectedIndex(Integer.parseInt(get("hpd","0")));
            if(kde.isSelected()!=flag("kde"))kde.doClick();
            check(pickers.get(0).isEnabled()==(top==4),"target choice not reflected in file button");
            log("SET\t"+combos.stream().map(JComboBox::getSelectedItem).toList()+"\t"+texts.subList(0,3).stream().map(t->t.getText()+"/"+t.isEnabled()).toList()+"\tkde="+kde.isSelected());
            return null;
        });
        if(!flag("quit")&&!flag("empty")){
            if(opt.containsKey("target"))swingFile(d,0,opt.get("target"));
            if(flag("drop"))dropInput(d,opt.get("input"));else swingFile(d,1,opt.get("input"));
            if(!flag("nooutput"))swingFile(d,2,opt.get("output"));
        }
        awt(()->{
            String action=flag("quit")?"Quit":"Run";
            log("CLICK\t"+action);
            controls(d,JButton.class).stream().filter(b->action.equals(b.getText())).findFirst().orElseThrow().doClick();
            return null;
        });
    }

    // Reflection is used only to compile the test with a JDK that lacks FX.
    // All invoked APIs are public methods of JavaFX controls.
    static Object invoke(Object self,String m,Class<?>[] params,Object... args)throws Exception{
        return self.getClass().getMethod(m,params).invoke(self,args);
    }
    static Object get(Object self,String m)throws Exception{return invoke(self,m,new Class<?>[0]);}
    static Object lookup(Object scene,String id)throws Exception{
        return invoke(scene,"lookup",new Class<?>[]{String.class},"#"+id);
    }
    static List<?> windows()throws Exception{
        return (List<?>)Class.forName("javafx.stage.Window").getMethod("getWindows").invoke(null);
    }
    static Object fxScene()throws Exception{
        for(int i=0;i<150;i++){
            Thread.sleep(80);
            try{
                Object scene=fx(()->{
                    for(Object win:windows()){
                        Object s=get(win,"getScene");
                        if(s!=null&&lookup(s,"treeType")!=null)return s;
                    }
                    return null;
                });
                if(scene!=null)return scene;
            }catch(InvocationTargetException e){
                if(!(e.getCause() instanceof IllegalStateException))throw e;
            }
        }
        throw new AssertionError("missing TreeAnnotator JavaFX dialog");
    }
    static void fxSet(Object s,String id,String value)throws Exception{
        Object field=lookup(s,id);
        check(!(Boolean)get(field,"isDisabled"),"disabled field "+id);
        invoke(field,"setText",new Class<?>[]{String.class},value);
        check(value.equals(get(field,"getText")),"text not accepted");
        log("SET\t"+id+"\t"+value);
    }
    static void fxChoice(Object s,String id,String value)throws Exception{
        Object field=lookup(s,id);
        Object items=get(field,"getItems");
        log("OPTIONS\t"+id+"\t"+get(field,"getValue")+"\t"+items);
        check(((List<?>)items).contains(value),"missing service "+value);
        invoke(field,"setValue",new Class<?>[]{Object.class},value);
        check(value.equals(get(field,"getValue")),"service not selected");
        log("SET\t"+id+"\t"+value);
    }
    static void fxChoose(Object s,int row,String id,String path)throws Exception{
        Object button=fx(()->{
            Object root=get(s,"getRoot");
            Set<?> set=(Set<?>)invoke(root,"lookupAll",new Class<?>[]{String.class},".button");
            for(Object b:set){
                if("Choose file...".equals(get(b,"getText"))){
                    Object r=Class.forName("javafx.scene.layout.GridPane").getMethod("getRowIndex",Class.forName("javafx.scene.Node")).invoke(null,b);
                    if(Integer.valueOf(row).equals(r))return b;
                }
            }
            throw new AssertionError("no picker at row "+row);
        });
        FutureTask<Object> clicked=new FutureTask<>(()->get(button,"fire"));
        Class.forName("javafx.application.Platform").getMethod("runLater",Runnable.class).invoke(null,clicked);
        Thread.sleep(700);
        pathKeys(path,true);
        if(!clicked.isDone()){
            Thread.sleep(540);
            if(!clicked.isDone())chord(KeyEvent.VK_ENTER);
        }
        clicked.get(5,TimeUnit.SECONDS);
        Object value=fx(()->get(lookup(s,id),"getText"));
        check(Path.of(path).toAbsolutePath().normalize().toString().equals(value),"JavaFX picker failed on "+id);
        log("PICK\t"+id+"\t"+path);
    }
    static void configureFx()throws Exception{
        Object s=fxScene();
        fx(()->{
            log("WINDOW\tJavaFX TreeAnnotator");
            for(String id:List.of("burninPercentage","posteriorLimit","targetTreeFile","inputTreeFile","outputFile")){
                Object field=lookup(s,id);
                log("DEFAULT\t"+id+"\t"+get(field,"getText")+"\tdisabled="+get(field,"isDisabled"));
            }
            fxSet(s,"burninPercentage",get("burn","10"));
            fxSet(s,"posteriorLimit",get("limit","0.0"));
            fxChoice(s,"treeType",topoFx.get(get("topology","mcc")));
            fxChoice(s,"nodeHeights",heightFx.get(get("height","ca")));
            Object low=lookup(s,"lowMemory");
            log("DEFAULT\tlowMemory\t"+get(low,"isSelected"));
            if((Boolean)get(low,"isSelected")!=flag("low"))get(low,"fire");
            log("SET\tlowMemory\t"+get(low,"isSelected"));
            check((Boolean)get(lookup(s,"targetTreeFileButton"),"isDisabled")!=opt.containsKey("target"),"unexpected target button");
            if(!flag("quit")&&!flag("pick")){
                if(opt.containsKey("target"))fxSet(s,"targetTreeFile",opt.get("target"));
                fxSet(s,"inputTreeFile",opt.get("input"));
                fxSet(s,"outputFile",opt.get("output"));
            }
            return null;
        });
        if(flag("pick")){
            keys=new Robot();keys.setAutoDelay(28);
            if(opt.containsKey("target"))fxChoose(s,5,"targetTreeFile",opt.get("target"));
            fxChoose(s,6,"inputTreeFile",opt.get("input"));
            fxChoose(s,7,"outputFile",opt.get("output"));
        }
        fx(()->{
            String action=flag("quit")?"Quit":"Run";
            Object root=get(s,"getRoot");
            Set<?> buttons=(Set<?>)invoke(root,"lookupAll",new Class<?>[]{String.class},".button");
            for(Object b:buttons){
                if(get(b,"getText").equals(action)){
                    log("CLICK\t"+action);
                    get(b,"fire");
                    return null;
                }
            }
            throw new AssertionError("missing action button");
        });
    }
    static String console(boolean fx)throws Exception{
        if(fx)return fx(()->{
            for(Object win:windows()){
                Object s=get(win,"getScene");
                if(s!=null){
                    Object view=lookup(s,"consoletextview");
                    if(view!=null)return String.valueOf(get(view,"getText"));
                }
            }
            return "";
        });
        return awt(()->{
            StringBuilder text=new StringBuilder();
            for(Window win:Window.getWindows()){
                if(win.isShowing())for(JTextArea area:controls(win,JTextArea.class))text.append(area.getText());
            }
            return text.toString();
        });
    }
    public static void main(String[] args){
        try{
            if(args[0].equals("drag-source")){
                dragSource(new File(args[1]),Integer.parseInt(args[2]),Integer.parseInt(args[3]));
                System.exit(0);
            }
            boolean fx=args[0].equals("fx");
            for(int i=1;i<args.length;i++){
                String[] v=args[i].split("=",2);opt.put(v[0],v[1]);
            }
            if(!fx&&opt.containsKey("seed")){
                long seed=Long.parseLong(opt.get("seed"));
                Class.forName("dr.math.MathUtils").getMethod("setSeed",long.class).invoke(null,seed);
                log("FIXED_FINGERPRINT_SEED\t"+seed);
            }
            Path output=Path.of(opt.get("output"));
            check(!Files.exists(output),"test output already exists");
            if(!fx){keys=new Robot();keys.setAutoDelay(24);}
            String name=fx?"beastfx.app.treeannotator.TreeAnnotator":"dr.app.tools.treeannotator.TreeAnnotator";
            Thread launch=new Thread(()->{
                try{
                    Class<?> app=Class.forName(name);
                    log("ENTRY\t"+name+"\t"+Path.of(app.getProtectionDomain().getCodeSource().getLocation().toURI()).getFileName());
                    app.getMethod("main",String[].class).invoke(null,(Object)new String[0]);
                }catch(Throwable e){e.printStackTrace(out);System.exit(7);}
            },"release-main");
            launch.start();
            if(fx)configureFx();else configureX();
            if(flag("quit")){System.exit(0);}
            String status="";
            for(int i=0;i<180;i++){
                Thread.sleep(90);
                status=console(fx);
                if(status.contains("Finished - Quit")||status.contains("No input file specified")||
                    status.contains("No output file specified")||status.contains("No target file specified")||
                    status.contains("No user target tree specified")||status.contains("should be less than 100"))break;
                if(Files.exists(output)&&Files.readString(output).trim().toLowerCase().endsWith("end;"))break;
            }
            log("CONSOLE\n"+status);
            boolean complete=Files.exists(output)&&Files.readString(output).trim().toLowerCase().endsWith("end;");
            log("RESULT\tcomplete="+complete);
            System.exit(complete?0:4);
        }catch(Throwable e){
            e.printStackTrace(out);
            System.exit(5);
        }
    }
}
