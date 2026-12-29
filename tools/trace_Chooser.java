// Exercise the no-positional-input path of each released LogAnalyser.
import java.awt.*;
import java.io.File;
import javax.swing.*;
class TraceChooser {
    static volatile boolean approved;
    public static void main(String[] args)throws Exception{
        File input=new File(args[1]).getAbsoluteFile();
        javax.swing.Timer poll=new javax.swing.Timer(30,null);
        long start=System.nanoTime();
        poll.addActionListener(event->{
            if(System.nanoTime()-start>12_000_000_000L){System.err.println("chooser timeout");System.exit(2);}
            for(Window w:Window.getWindows()){
                if(!w.isShowing())continue;
                if(w instanceof FileDialog){
                    FileDialog chooser=(FileDialog)w;
                    System.err.println("CHOOSER FileDialog "+chooser.getTitle());System.err.flush();
                    chooser.setDirectory(input.getParent());chooser.setFile(input.getName());
                    approved=true;
                    poll.stop();chooser.setVisible(false);return;
                }
                if(w instanceof Container){
                    JFileChooser chooser=locate(w);
                    if(chooser!=null){
                        System.err.println("CHOOSER JFileChooser "+chooser.getDialogTitle());System.err.flush();
                        if(chooser.isMultiSelectionEnabled())chooser.setSelectedFiles(new File[]{input});else chooser.setSelectedFile(input);
                        approved=true;
                        poll.stop();chooser.approveSelection();return;
                    }
                }
            }
        });
        poll.start();
        Class.forName(args[0]).getMethod("main",String[].class).invoke(null,(Object)new String[0]);
        System.exit(approved?0:1);
    }
    static JFileChooser locate(Component root){
        if(root instanceof JFileChooser)return (JFileChooser)root;
        if(root instanceof Container)for(Component c:((Container)root).getComponents()){
            JFileChooser result=locate(c);if(result!=null)return result;
        }
        return null;
    }
}
