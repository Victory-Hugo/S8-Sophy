// Test-only GUI driver. Runs the unmodified release entry point in an isolated Xvfb.
import java.awt.*;
import java.awt.datatransfer.*;
import java.awt.event.*;
import java.io.*;
import java.util.*;
import java.nio.file.*;
import java.util.concurrent.*;
import javax.swing.*;
import dr.app.tools.logcombiner.LogCombiner;

public class SwingCombiner {
    private static final PrintStream evidence = System.out;
    private static <T> T ui(Callable<T> c) throws Exception {
        FutureTask<T> task = new FutureTask<>(c);
        SwingUtilities.invokeLater(task);
        return task.get(12,TimeUnit.SECONDS);
    }
    private static <T> T await(Callable<T> c, String message) throws Exception {
        long start=System.nanoTime();
        while (System.nanoTime()-start<12_000_000_000L) {
            T result=ui(c);
            if(result!=null)return result;
            Thread.sleep(30);
        }
        throw new AssertionError(message);
    }
    private static <T extends Component> void walk(Component root, Class<T> kind, ArrayList<T> out) {
        if (kind.isInstance(root))out.add(kind.cast(root));
        if(root instanceof Container)
            for(Component child:((Container)root).getComponents())walk(child,kind,out);
    }
    private static <T extends Component> ArrayList<T> all(Component root, Class<T> kind) {
        ArrayList<T> out=new ArrayList<>();
        walk(root,kind,out);
        return out;
    }
    private static AbstractButton button(Component root, String name) {
        for(AbstractButton b:all(root,AbstractButton.class)){
            if(name.equals(b.getText()) || b.getAction()!=null&&name.equals(b.getAction().getValue(Action.NAME)))return b;
        }
        throw new AssertionError("button missing "+name);
    }
    private static void verify(boolean b,String msg) {
        if(!b)throw new AssertionError(msg);
    }
    private static void choose(JDialog root,String action,File file) throws Exception{
        SwingUtilities.invokeLater(()->button(root,action).doClick());
        FileDialog picker=await(()->{
            for (Window w:Window.getWindows())
                if(w instanceof FileDialog&&w.isShowing())return (FileDialog)w;
            return null;
        },"file dialog unavailable");
        ui(()->{
            picker.setDirectory(file.getAbsoluteFile().getParent());
            picker.setFile(file.getName());
            picker.setVisible(false);
            return true;
        });
        evidence.println("picker "+action+" file="+file.getName());
    }
    private static void drop(JDialog root,JTable table,File file)throws Exception{
        final JWindow[] origin={null};
        final Point[] points=ui(()->{
            JWindow window=new JWindow(root);
            origin[0]=window;
            JLabel src=new JLabel("Synthetic file");
            src.setPreferredSize(new Dimension(130,60));
            src.setTransferHandler(new TransferHandler(){
                public int getSourceActions(JComponent component){return COPY;}
                protected Transferable createTransferable(JComponent component){
                    return new Transferable(){
                        public DataFlavor[] getTransferDataFlavors(){return new DataFlavor[]{DataFlavor.javaFileListFlavor};}
                        public boolean isDataFlavorSupported(DataFlavor f){return f.equals(DataFlavor.javaFileListFlavor);}
                        public Object getTransferData(DataFlavor f){return Collections.singletonList(file);}
                    };
                }
            });
            src.addMouseListener(new MouseAdapter(){
                public void mousePressed(MouseEvent e){src.getTransferHandler().exportAsDrag(src,e,TransferHandler.COPY);}
            });
            window.add(src);
            window.pack();window.setLocation(5,100);window.setVisible(true);
            Point target=table.getParent().getLocationOnScreen();target.translate(40,50);
            return new Point[]{new Point(40,125),target};
        });
        Robot robot=new Robot();robot.setAutoDelay(15);
        robot.mouseMove(points[0].x,points[0].y);
        robot.mousePress(InputEvent.BUTTON1_DOWN_MASK);
        for(int j=1;j<=32;j++) robot.mouseMove((points[0].x*(32-j)+points[1].x*j)/32,(points[0].y*(32-j)+points[1].y*j)/32);
        robot.delay(250);robot.mouseRelease(InputEvent.BUTTON1_DOWN_MASK);
        await(()->table.getRowCount()==1?true:null,"drag/drop not delivered");
        ui(()->{origin[0].dispose();return true;});
        evidence.println("drop accepted");
    }
    private static void drive(String[] args)throws Exception{
        // output, mode (states/samples/percent/tree/quit), one or two input files
        String mode=args[1];
        File output=new File(args[0]);
        JDialog root=await(()->{
            for (Window w:Window.getWindows())
                if(w instanceof JDialog&&w.isShowing()&&!all(w,JTable.class).isEmpty())return (JDialog)w;
            return null;
        },"no combiner dialog");
        JTable table=ui(()->{
            ArrayList<JComboBox> combos=all(root,JComboBox.class);
            verify(combos.size()==2,"expected two selectors");
            verify(combos.get(0).getSelectedIndex()==0&&combos.get(1).getSelectedIndex()==0,"initial selectors");
            for(JCheckBox b:all(root,JCheckBox.class))verify(!b.isSelected(),"default enabled");
            verify(!button(root,"-").isEnabled(),"delete should be disabled");
            evidence.println("default file=log burnin=states decimal=false renumber=false resample=false delete=false");
            if(mode.equals("tree"))combos.get(0).setSelectedIndex(1);
            combos.get(1).setSelectedIndex(mode.equals("samples")?1:mode.equals("percent")?2:0);
            return all(root,JTable.class).get(0);
        });
        if(mode.equals("quit")) {
            evidence.println("action Quit");
            ui(()->{button(root,"Quit").doClick();return true;});
            System.exit(0);
        }
        choose(root,"+",new File(args[2]));
        ui(()->{
            verify(table.getRowCount()==1,"first row");
            verify(table.getValueAt(0,1).equals(0),"X default burnin");
            verify(button(root,"-").isEnabled(),"delete should be enabled");
            button(root,"-").doClick();
            verify(table.getRowCount()==0,"remove row");
            evidence.println("default row burnin=0 add/remove verified");
            return true;
        });
        if(mode.equals("drop"))drop(root,table,new File(args[2]));
        else for(int i=2;i<args.length;i++)choose(root,"+",new File(args[i]));
        ui(()->{
            verify(table.getRowCount()==args.length-2,"wrong number of files");
            for(int i=0;i<table.getRowCount();i++){
                int burn=mode.equals("percent")?10+10*i:mode.equals("samples")?i+1:mode.equals("states")?1000*(i+1):0;
                table.setValueAt(burn,i,1);
                verify(table.getValueAt(i,1).equals(burn),"burnin not committed");
                evidence.println("chain "+(i+1)+" "+table.getColumnName(1)+"="+burn);
            }
            if(mode.equals("states")||mode.equals("tree")) {
                for(JCheckBox b:all(root,JCheckBox.class))b.doClick();
                for(JTextField tf:all(root,JTextField.class)){
                    if(tf.isEditable()&&tf.isEnabled())tf.setText("2000");
                }
                evidence.println("selected decimal=true renumber=true resample=2000");
            }
            return true;
        });
        choose(root,"Choose File...",output);
        ui(()->{button(root,"Run").doClick();return true;});
        long start=System.nanoTime();
        boolean verified=false;
        while(System.nanoTime()-start<12_000_000_000L){
            if(output.isFile()&&output.length()>0){
                boolean done=ui(()->{
                    for(Window w:Window.getWindows())for(JTextArea area:all(w,JTextArea.class))
                        if(area.getText().contains("Finished"))return true;
                    return false;
                });
                if(done){verified=true;break;}
            }
            Thread.sleep(30);
        }
        verify(verified&&output.isFile()&&output.length()>0,"no closed output");
        evidence.println("action Run bytes="+output.length());
        System.exit(0);
    }
    public static void main(String[] args)throws Exception{
        Thread runner=new Thread(()->{
            try{drive(args);}
            catch(Throwable e){e.printStackTrace(evidence);System.exit(2);}
        });
        runner.start();
        LogCombiner.main(new String[]{});
    }
}
